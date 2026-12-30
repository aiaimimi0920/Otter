//! Keep blocking OS pipe operations off the lease polling loop. Buffer at most
//! four raw inbound frames; parse only the one being consumed by the owner.
use super::{Duration, Result, Value, EXIT, WIRE};
use crate::json_utf8::{from_slice, JsonByteLimit};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::Child,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread::{Builder, JoinHandle},
};

const LIMIT: usize = 1024 * 1024;
type WriteRequest = (Vec<u8>, SyncSender<Result<()>>);

pub(super) struct Pipes {
    input: Option<SyncSender<WriteRequest>>,
    output: Option<Receiver<Result<Vec<u8>>>>,
    threads: Vec<JoinHandle<()>>,
}

impl Pipes {
    pub(super) fn open(child: &mut Child) -> Result<Self> {
        let mut stdin = child.stdin.take().ok_or(EXIT)?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or(EXIT)?);
        let (input, writes) = mpsc::sync_channel::<WriteRequest>(1);
        let (frames, output) = mpsc::sync_channel(4);
        let writer = Builder::new()
            .name("orch-stdin".into())
            .spawn(move || {
                while let Ok((bytes, reply)) = writes.recv() {
                    let result = stdin
                        .write_all(&bytes)
                        .and_then(|_| stdin.flush())
                        .map_err(|_| EXIT);
                    if reply.send(result).is_err() || result.is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| EXIT)?;
        let reader = Builder::new()
            .name("orch-stdout".into())
            .spawn(move || loop {
                let line = read_frame(&mut stdout);
                let stop = line.is_err();
                if frames.send(line).is_err() || stop {
                    break;
                }
            });
        let Ok(reader) = reader else {
            drop(input);
            let _ = writer.join();
            return Err(EXIT);
        };
        Ok(Self {
            input: Some(input),
            output: Some(output),
            threads: vec![writer, reader],
        })
    }

    pub(super) fn send(&self, bytes: Vec<u8>) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.input
            .as_ref()
            .ok_or(EXIT)?
            .try_send((bytes, tx))
            .map_err(|_| EXIT)?;
        // Never retry a write without its receipt: it may have reached the node.
        rx.recv_timeout(Duration::from_secs(3))
            .map_err(|_| "orch_node_write_failed")?
    }

    pub(super) fn try_recv(&self) -> Result<Option<Value>> {
        match self.output.as_ref().ok_or(EXIT)?.try_recv() {
            Ok(bytes) => from_slice(&bytes?).map(Some).map_err(|_| WIRE),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(EXIT),
        }
    }

    pub(super) fn close(&mut self) {
        self.input.take();
        self.output.take();
    }

    pub(super) fn join(&mut self) {
        for worker in self.threads.drain(..) {
            let _ = worker.join();
        }
    }
}

pub(super) fn encode(frame: &Value) -> Result<Vec<u8>> {
    if !frame["type"].is_string() || frame.get("event").is_some() {
        return Err(WIRE);
    }
    let mut bytes = Vec::new();
    JsonByteLimit::vec(LIMIT, &mut bytes)
        .write_json(frame)
        .map_err(|_| WIRE)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn read_frame(reader: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if reader
        .take((LIMIT + 2) as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| EXIT)?
        == 0
    {
        return Err(EXIT);
    }
    if bytes.pop() != Some(b'\n') {
        return Err(WIRE);
    }
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    if bytes.is_empty() || bytes.len() > LIMIT || bytes.contains(&b'\r') {
        return Err(WIRE);
    }
    Ok(bytes)
}

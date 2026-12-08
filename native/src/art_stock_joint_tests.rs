//! Official stock package through the native signed worker and real Loom service dispatcher.
use super::*;
use crate::{
    surface_javascript::{
        signed::runtime::Content,
        signed::runtime::{Operation, Runtime},
        Frame,
    },
    surface_javascript_wire::result::ResolvedOutput,
    surface_scene::Node,
    surface_viewport::Viewport,
};
use std::sync::{
    mpsc::{self, Receiver},
    Mutex,
};

fn find<'a>(node: &'a Node, prop: &str, value: &str) -> Option<&'a Node> {
    if node.props().get(prop).and_then(serde_json::Value::as_str) == Some(value) {
        return Some(node);
    }
    node.children()
        .iter()
        .find_map(|child| find(child, prop, value))
}

pub(super) fn observe(
    prepared: Prepared,
    view: crate::surface_live_binding::Binding,
    binding: &wire::Binding,
    root: &std::path::Path,
    sustain: bool,
    ready_marker: &str,
) -> Observed {
    assert_eq!(binding.art_id, "neuro.official/custom-stock-monitor");
    let viewport = Viewport::new([900, 900], 96).unwrap();
    let permit = prepared.execution_permit();
    let (expiry, deadline, grant_id) = {
        let permit = permit.lock().unwrap();
        let (expiry, deadline) = permit.deadline(true);
        (expiry, deadline, permit.grant_id().to_owned())
    };
    let started = Instant::now();
    if sustain {
        assert!(deadline.saturating_duration_since(started) > Duration::from_secs(290));
    }
    let (notify, wakes) = mpsc::sync_channel(1);
    let mut runtime = Runtime::start_content_notified(
        prepared,
        view,
        Content::empty(json!({"revision":1,"scene":{"id":"root","type":"column","children":[]},"state":{"inputs":{}}})),
        true,
        Some(viewport),
        Arc::new(move || {
            let _ = notify.try_send(());
        }),
    )
    .unwrap();
    let mut frame = take_frame(&mut runtime, binding, &wakes);
    assert!(frame.result.is_none());
    assert!(frame.timer_delay_ms.is_some_and(|delay| delay <= 1000));
    let mut quotes = 0;
    loop {
        let delay = frame.timer_delay_ms.expect("active stock refresh timer");
        let next = Instant::now() + Duration::from_millis(u64::from(delay) + 10);
        assert!(
            next < deadline + Duration::from_secs(70),
            "no quote beyond initial expiry"
        );
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let submitted_at = now_ms();
        let after_expiry = Instant::now() >= deadline && submitted_at >= expiry;
        runtime.submit(binding, Operation::Timer(viewport)).unwrap();
        frame = take_frame(&mut runtime, binding, &wakes);
        let Some(quote) = read_quote(&frame) else {
            assert_ne!(quotes, 0, "initial timer must publish a quote");
            continue;
        };
        quotes += 1;
        if quotes == 1 {
            write_once(
                &root.join(ready_marker),
                &serde_json::to_vec(&quote).unwrap(),
            );
        }
        if !sustain {
            break;
        }
        if after_expiry && started.elapsed() > Duration::from_secs(300) {
            let successor = permit.lock().unwrap();
            assert_ne!(grant_id, successor.grant_id());
            assert!(successor.deadline(true).0 > submitted_at);
            assert!(quotes >= 3, "missing interim refreshes");
            let evidence = json!({
                "quote": quote,
                "quoteCount": quotes,
                "elapsedMs": started.elapsed().as_millis(),
                "originalExpiresAtMs": expiry,
                "postExpirySubmitAtMs": submitted_at,
                "renewedInSameRuntime": true
            });
            write_once(
                &root.join("stock-quote-sustained.json"),
                &serde_json::to_vec(&evidence).unwrap(),
            );
            break;
        }
    }
    Observed {
        runtime,
        frame,
        wakes,
        permit,
        viewport,
    }
}

pub(super) struct Observed {
    runtime: Runtime,
    frame: Frame,
    wakes: Receiver<()>,
    permit: Arc<Mutex<crate::art_execution_grant::Permit>>,
    viewport: Viewport,
}

impl Observed {
    pub(super) fn grant_id(&self) -> String {
        self.permit.lock().unwrap().grant_id().to_owned()
    }
    fn refresh(
        &mut self,
        binding: &wire::Binding,
    ) -> Result<(), crate::surface_javascript::signed::runtime::Error> {
        // The native scene publishes the button's visible label, not its HTML aria-label.
        let refresh =
            find(self.frame.scene.root(), "label", "↻").expect("explicit stock Refresh button");
        self.runtime.submit(
            binding,
            Operation::ClickAt(refresh.id().to_owned(), self.viewport),
        )
    }
    pub(super) fn expect_outage(&mut self, binding: &wire::Binding) {
        self.refresh(binding)
            .expect("dispatch while TLS is unavailable");
        let frame = take_frame(&mut self.runtime, binding, &self.wakes);
        assert!(
            frame.result.is_none(),
            "disconnected runtime published a quote"
        );
        assert!(find(frame.scene.root(), "text", "Quote error").is_some());
        self.runtime.request_stop();
    }
    pub(super) fn check_revocation(mut self, binding: &wire::Binding, root: &std::path::Path) {
        wait_for_revocation(root);
        if self.refresh(binding).is_ok() {
            if let Ok(frame) = wait_frame(&mut self.runtime, binding, &self.wakes) {
                assert!(
                    frame.result.is_none(),
                    "revoked refresh published a new quote"
                );
                assert!(find(frame.scene.root(), "text", "Quote error").is_some());
            }
        }
        self.runtime.request_stop();
    }
}

pub(super) fn wait_for_signal(root: &std::path::Path, marker: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.join(marker).exists() {
        assert!(
            Instant::now() < deadline,
            "missing fixture signal: {marker}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn take_frame(runtime: &mut Runtime, binding: &wire::Binding, wakes: &Receiver<()>) -> Frame {
    wait_frame(runtime, binding, wakes).expect("native stock worker reply")
}

fn wait_frame(
    runtime: &mut Runtime,
    binding: &wire::Binding,
    wakes: &Receiver<()>,
) -> Result<Frame, crate::surface_javascript::signed::runtime::Error> {
    let deadline = Instant::now() + Duration::from_secs(65);
    loop {
        if let Some(result) = runtime.take_reply(binding) {
            return result;
        }
        if let Some(result) = runtime.take_exit() {
            return Err(result.expect_err("stock worker exited without a frame"));
        }
        wakes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("no native stock worker reply before deadline");
    }
}

fn read_quote(frame: &Frame) -> Option<serde_json::Value> {
    let result = frame.result.as_ref()?;
    let ResolvedOutput::Value(quote) = &result.outputs["quote"] else {
        panic!("quote must be a value");
    };
    assert_eq!(quote["code"], "SZ000034");
    assert!(quote["price"].as_f64().is_some_and(|price| price > 0.0));
    let name = quote["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap();
    assert!(find(frame.scene.root(), "text", name).is_some());
    Some(json!({"code":quote["code"],"price":quote["price"],"rendered":true}))
}

use super::*;
impl Panel {
    pub(super) fn load(&mut self, m: &mut Model) -> Result<bool> {
        let l = &mut self.loading;
        let n = self.workers.notify.clone();
        if m.lib != 0 && !l.loaded {
            let Some(s) = self.source.clone() else {
                return Ok(false);
            };
            if l.index.is_none() {
                l.index =
                    index::Job::start(&self.workers.index, s, n).map_err(|_| Error::from(E_FAIL))?
            }
            if let Some(rows) = l.index.as_mut().and_then(|j| j.poll()) {
                l.loaded = true;
                l.index = None;
                for (slot, row) in rows.into_iter().enumerate() {
                    if let Ok(entries) = row {
                        self.frozen_index[slot] = Some(entries);
                    }
                }
                let entries = self.frozen_index[m.lib - 1]
                    .take()
                    .ok_or_else(|| Error::from(E_FAIL))?;
                m.entries = entries;
                m.filter();
                return Ok(true);
            }
            return Ok(false);
        }
        if let Some(result) = l.job.as_mut().and_then(|j| j.poll()) {
            l.job = None;
            match result.map_err(|_| Error::from(E_FAIL))? {
                Images::History(d) => {
                    self.history_previews.publish(d, &m.data);
                    m.thumbs = m
                        .data
                        .screenshots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| Some((i, self.history_previews.get(s)?.small.clone())))
                        .collect();
                }
                Images::Frozen(t) => {
                    if m.lib != 0 {
                        self.frozen_thumbs[m.lib - 1] = t.clone();
                    }
                    m.thumbs = t;
                }
            }
            return Ok(true);
        }
        if l.job.is_some() {
            return Ok(false);
        }
        let slot = &self.workers.flyout;
        if m.lib == 0 {
            if let Some(batch) = self.history_previews.batch(&m.data) {
                l.job = slot
                    .start("otter-tray-history", n, move |_| {
                        Images::History(batch.decode())
                    })
                    .map_err(|_| Error::from(E_FAIL))?;
            }
        } else if let Some(s) = self.source.clone() {
            // Only decode visible indices, even when search hits are far apart.
            let visible: Vec<_> = m
                .grid()
                .filter_map(|(hit, _)| {
                    if let Hit::Card(i) = hit {
                        Some(i)
                    } else {
                        None
                    }
                })
                .collect();
            if visible != l.requested {
                let ids = visible.clone();
                let k = kind(m.lib);
                l.job = slot
                    .start("otter-tray-cards", n, move |stop| {
                        let mut out = vec![];
                        if let Ok(data) = crate::session_library::decode(&s, k) {
                            for i in ids {
                                if stop.load(std::sync::atomic::Ordering::Acquire) {
                                    break;
                                }
                                let Some(e) = data.entries().get(i) else {
                                    continue;
                                };
                                if let Some(t) =
                                    [e.window.preview_src.as_deref(), e.window.src.as_deref()]
                                        .into_iter()
                                        .flatten()
                                        .find_map(|uri| preview::image(uri, stop))
                                {
                                    out.push((i, t))
                                }
                            }
                        }
                        Images::Frozen(out)
                    })
                    .map_err(|_| Error::from(E_FAIL))?;
                if l.job.is_some() {
                    l.requested = visible
                }
            }
        }
        Ok(false)
    }
}

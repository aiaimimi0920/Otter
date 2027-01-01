//! Present one coherent stack, including per-card receipts, then place tooltips last.
use super::*;

// Do not restore a hidden stack or start a new delivery when only the palette changed.
pub(in crate::desktop) fn refresh_theme() {
    if DOCK.with_borrow(|d| !d.model.is_empty() && !d.model.is_suspended()) {
        sync_windows();
    }
}

pub(in crate::desktop) fn sync_windows() {
    super::super::strip_theme::register_refresh(refresh_theme);
    // Moving/hiding HWNDs may synchronously dispatch mouse-leave messages. While
    // owners are checked out, a nested render must not create another stack.
    if DOCK.with_borrow_mut(|d| {
        if d.syncing {
            d.resync = true;
            return true;
        }
        d.syncing = true;
        false
    }) {
        return;
    }
    loop {
        present_stack();
        if !DOCK.with_borrow_mut(|d| {
            d.syncing = std::mem::take(&mut d.resync);
            d.syncing
        }) {
            break;
        }
    }
}

fn present_stack() {
    unsafe {
        let (empty, suspended, expansion, count, anchor, hover_ear, existing_cards) = DOCK
            .with_borrow_mut(|d| {
                (
                    d.model.is_empty(),
                    d.model.is_suspended(),
                    d.model.expansion(),
                    d.model.len(),
                    d.anchor,
                    d.hover_ear,
                    std::mem::take(&mut d.cards),
                )
            });
        let mut cards = existing_cards;
        if empty || suspended {
            for c in &mut cards {
                c.hide();
            }
            let (mut ear, mut tip) =
                DOCK.with_borrow_mut(|d| (std::mem::take(&mut d.ear), std::mem::take(&mut d.tip)));
            ear.hide();
            tip.hide();
            DOCK.with_borrow_mut(|d| {
                d.cards = cards;
                d.ear = ear;
                d.tip = tip;
            });
            return;
        }

        let (work, dpi) = monitor_work_and_dpi(anchor);
        let ocr_active = crate::desktop::silent_ocr_job::is_busy();
        let (lay, remaining, now, dragged_ids, hover_card_id, hover_hit) =
            DOCK.with_borrow_mut(|d| {
                let now = d.now_ms();
                d.model.set_ocr_busy(ocr_active || d.has_progress(), now);
                let lay = d.model.layout(work, dpi);
                if d.hover_card_id
                    .is_some_and(|id| !lay.cards.iter().any(|s| s.id == id))
                {
                    d.clear_card_hover();
                }
                (
                    lay,
                    d.model.remaining_fraction(now),
                    Instant::now(),
                    d.drag.dragged_ids.clone(),
                    d.hover_card_id,
                    d.hover_hit,
                )
            });
        let (mut ear, corner, pulse) = DOCK.with_borrow_mut(|d| {
            (
                std::mem::take(&mut d.ear),
                d.model.corner(),
                d.pulse_until.is_some_and(|end| end > now),
            )
        });
        let _ = ear.present(
            lay.ear_rect,
            dpi,
            expansion,
            count,
            hover_ear || pulse,
            corner,
        );
        DOCK.with_borrow_mut(|d| {
            d.ocr_active = ocr_active;
            d.ear = ear;
        });

        let needed = lay.cards.len();
        while cards.len() < needed {
            match CardWindow::create(0) {
                Ok(c) => cards.push(c),
                Err(_) => break,
            }
        }
        // Match existing owners first. A new leading slot must not steal a live receipt.
        for (idx, slot) in lay.cards.iter().take(cards.len()).enumerate() {
            if let Some(pos) = cards.iter().position(|c| c.item_id == slot.id) {
                cards.swap(idx, pos);
            }
        }
        let horizontal = corner == otter_core::wave3_prefs::DockCorner::TopCenter;
        let leading = |r: WorkArea| if horizontal { r.left } else { r.top };
        let top = lay.cards.iter().map(|s| leading(s.rect)).min();
        let bottom = lay.cards.iter().map(|s| leading(s.rect)).max();
        for (card, slot) in cards.iter_mut().zip(&lay.cards) {
            card.rebind(slot.id);
            let is_top = Some(leading(slot.rect)) == top;
            let is_bottom = Some(leading(slot.rect)) == bottom;
            let alpha = if dragged_ids.contains(&slot.id) {
                90
            } else {
                255
            };
            // Keep only an Arc to thumbnail pixels across reentrant HWND updates.
            let spec = DOCK.with_borrow_mut(|d| {
                let item = d.items.iter_mut().find(|it| it.id == slot.id)?;
                let image = item.payload.image();
                if let Some(image) = image.filter(|_| std::mem::take(&mut item.preview_pending)) {
                    item.thumb = build_thumbnail(image);
                    d.qr.enqueue(item.id, image.clone());
                }
                let notice = item
                    .notice
                    .as_ref()
                    .filter(|(_, expires)| expires.is_none_or(|end| end > now))
                    .map(|(r, _)| r.clone());
                Some((
                    CardSpec {
                        thumb: item.thumb.clone(),
                        text: match &item.payload {
                            super::Payload::Text(text) => Some(text.clone()),
                            _ => None,
                        },
                        src_width: image.map_or(0, |i| i.width),
                        src_height: image.map_or(0, |i| i.height),
                        locked: slot.locked,
                        selected: slot.selected,
                        has_qr: item.qr_text.is_some(),
                        delivered: item.delivery.filter(|(t, _)| *t > now).map(|(_, btn)| btn),
                        ocr_busy: matches!(notice.as_deref(), Some(Receipt::Recognizing(_))),
                        showing_notice: notice.is_some(),
                        card_hovered: hover_card_id == Some(slot.id),
                        hot_hit: if hover_card_id == Some(slot.id) {
                            hover_hit
                        } else {
                            None
                        },
                        remaining: if slot.locked { 1.0 } else { remaining },
                        overflow_above: if is_top { lay.overflow_above } else { 0 },
                        overflow_below: if is_bottom { lay.overflow_below } else { 0 },
                    },
                    notice,
                ))
            });
            if let Some((spec, receipt)) = spec {
                if let Err(err) = card.present(slot.rect, dpi, &spec, alpha, receipt) {
                    card.hide();
                    eprintln!("native-qa-present: {err}");
                }
            } else {
                card.hide();
            }
        }
        for c in cards.iter_mut().skip(needed) {
            c.hide();
        }
        DOCK.with_borrow_mut(|d| {
            d.cards = cards;
            d.sync_timer();
        });
        events::sync_tip(&lay, work, dpi);
    }
}

impl DockState {
    // The main loop sleeps on native messages. Keep waking it for pending jobs,
    // including QR jobs first enqueued while presenting a folded mirror.
    pub(super) fn sync_timer(&mut self) {
        let needed = !self.model.is_suspended()
            && !self.model.is_empty()
            && ((self.model.is_expanded() && !self.model.countdown_paused())
                || self.model.hover_pending()
                || self.pulse_until.is_some()
                || self.ocr_active
                || self.drag.is_busy()
                || self.copy.pending()
                || self.qr.pending()
                || self
                    .items
                    .iter()
                    .any(|it| it.delivery.is_some() || it.notice.is_some()));
        unsafe {
            self.ear.set_timer(needed);
        }
    }
}

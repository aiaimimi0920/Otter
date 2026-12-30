//! Shared card geometry, hit-testing, Fluent tooltip keys, and pointer state for Quick Access cards.
use otter_core::quick_access_model::scale_dip;
use windows::Win32::Foundation::{POINT, RECT};

pub(super) const BAR_H_DIP: i32 = 30;
pub(super) const PROGRESS_H_DIP: i32 = 2;
pub(super) const PAD_DIP: i32 = 6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CardButton {
    Pin,
    PinEdit,
    Ocr,
    Copy,
    QuickSave,
    Delete,
}

impl CardButton {
    pub(super) fn buttons(text: bool) -> &'static [Self] {
        if text {
            &[Self::Pin, Self::Copy, Self::Delete]
        } else {
            &Self::ALL
        }
    }
    pub(super) const ALL: [Self; 6] = [
        Self::Pin,
        Self::PinEdit,
        Self::Ocr,
        Self::Copy,
        Self::QuickSave,
        Self::Delete,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CardHit {
    LockBadge,
    QrBadge,
    Button(CardButton),
    Thumbnail,
}

pub(super) fn tooltip_key(hit: CardHit, locked: bool) -> Option<&'static str> {
    match hit {
        CardHit::LockBadge => Some(if locked {
            "qa-tip-unlock"
        } else {
            "qa-tip-lock"
        }),
        CardHit::QrBadge => Some("qa-tip-qr"),
        CardHit::Button(CardButton::Pin) => Some("qa-tip-pin"),
        CardHit::Button(CardButton::PinEdit) => Some("qa-tip-pin-edit"),
        CardHit::Button(CardButton::Ocr) => Some("qa-tip-ocr"),
        CardHit::Button(CardButton::Copy) => Some("qa-tip-copy"),
        CardHit::Button(CardButton::QuickSave) => Some("qa-tip-save"),
        CardHit::Button(CardButton::Delete) => Some("qa-tip-delete"),
        CardHit::Thumbnail => None,
    }
}

pub(super) fn thumb_rect(w: i32, h: i32, dpi: u32) -> RECT {
    let pad = scale_dip(PAD_DIP, dpi);
    let bar_h = scale_dip(BAR_H_DIP, dpi);
    let prog_h = scale_dip(PROGRESS_H_DIP, dpi);
    RECT {
        left: pad,
        top: pad,
        right: (w - pad).max(pad + 1),
        bottom: (h - bar_h - prog_h).max(pad + 1),
    }
}

pub(super) fn toolbar_rect(w: i32, h: i32, dpi: u32) -> RECT {
    let prog_h = scale_dip(PROGRESS_H_DIP, dpi);
    let bar_h = scale_dip(BAR_H_DIP, dpi);
    RECT {
        left: 1,
        top: (h - prog_h - bar_h).max(0),
        right: (w - 1).max(1),
        bottom: (h - prog_h).max(0),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) fn button_rect(w: i32, h: i32, dpi: u32, btn: CardButton) -> RECT {
    action_rect(w, h, dpi, btn, false)
}

pub(super) fn action_rect(w: i32, h: i32, dpi: u32, btn: CardButton, text: bool) -> RECT {
    let bar = toolbar_rect(w, h, dpi);
    let buttons = CardButton::buttons(text);
    let count = buttons.len() as i32;
    let idx = buttons.iter().position(|&b| b == btn).unwrap_or(0) as i32;
    let total_w = (bar.right - bar.left).max(count);
    let cell_w = total_w / count;
    let left = bar.left + idx * cell_w;
    let right = if idx + 1 == count {
        bar.right
    } else {
        left + cell_w
    };
    RECT {
        left: left + scale_dip(2, dpi),
        top: bar.top + scale_dip(3, dpi),
        right: right - scale_dip(2, dpi),
        bottom: bar.bottom - scale_dip(3, dpi),
    }
}

pub(super) fn lock_badge_rect(dpi: u32) -> RECT {
    let pad = scale_dip(PAD_DIP + 4, dpi);
    let sz = scale_dip(20, dpi);
    RECT {
        left: pad,
        top: pad,
        right: pad + sz,
        bottom: pad + sz,
    }
}

pub(super) fn qr_badge_rect(dpi: u32) -> RECT {
    let lock = lock_badge_rect(dpi);
    let gap = scale_dip(4, dpi);
    let sz = scale_dip(20, dpi);
    RECT {
        left: lock.right + gap,
        top: lock.top,
        right: lock.right + gap + sz,
        bottom: lock.top + sz,
    }
}

pub(super) fn hit_rect(w: i32, h: i32, dpi: u32, hit: CardHit, text: bool) -> RECT {
    match hit {
        CardHit::LockBadge => lock_badge_rect(dpi),
        CardHit::QrBadge => qr_badge_rect(dpi),
        CardHit::Button(btn) => action_rect(w, h, dpi, btn, text),
        CardHit::Thumbnail => thumb_rect(w, h, dpi),
    }
}

pub(super) fn contains(rc: RECT, pt: POINT) -> bool {
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

pub(super) fn hit_test(
    w: i32,
    h: i32,
    dpi: u32,
    pt: POINT,
    has_qr: bool,
    text: bool,
) -> Option<CardHit> {
    if contains(lock_badge_rect(dpi), pt) {
        return Some(CardHit::LockBadge);
    }
    if has_qr && contains(qr_badge_rect(dpi), pt) {
        return Some(CardHit::QrBadge);
    }
    for &btn in CardButton::buttons(text) {
        if contains(action_rect(w, h, dpi, btn, text), pt) {
            return Some(CardHit::Button(btn));
        }
    }
    if contains(thumb_rect(w, h, dpi), pt) {
        return Some(CardHit::Thumbnail);
    }
    None
}

//! Streamlined dark-glass Watermark Settings modal:
//! - Subtab 0: Visible watermark (6-way position pills, modern color swatch, sliders, conditional tile fields)
//! - Subtab 1: Invisible blind watermark (DCT / DWT / LSB algorithm selector, strength, passkey, ×32 lens)
//! - Subtab 2: Built-in blind watermark detector (inspect local files or clipboard)
use super::{label, read_field, Mark, USER};
use crate::desktop::{
    color_dialog, dialog_controls,
    modal_shell::{self, controls::Style},
    modal_slider::{RangeSlider, SLIDER_CHANGED},
};
use crate::stroke_style::Color;
use crate::ui_text::text;
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*,
        },
    },
};

#[path = "watermark_dialog_invisible.rs"]
mod inv;
#[path = "watermark_dialog_template.rs"]
mod tpl;
use tpl::*;

struct Session<'a> {
    preview: super::worker::Preview,
    resolve: &'a dyn Fn() -> Option<String>,
    size_slider: Option<RangeSlider>,
    opacity_slider: Option<RangeSlider>,
    tab: u8,
    xray: bool,
    detector: inv::Detector,
    ready: bool,
    valid: bool,
    value: Mark,
    error: Option<windows::core::Error>,
}

unsafe fn sync_slider_labels(h: HWND, s: &Mark) {
    let _ = label(h, VIS_SIZE_VAL, &format!("{} px", s.size));
    let _ = label(h, VIS_OPACITY_VAL, &format!("{}%", s.opacity));
}

unsafe fn init(h: HWND, session: &mut Session<'_>) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    modal_shell::inherit_export(h)?;
    let buttons: Vec<i32> = [
        TAB_VIS,
        TAB_INV,
        TAB_DET,
        VIS_SWITCH,
        VIS_COLOR_BTN,
        INV_SWITCH,
        INV_ALG_DCT,
        INV_ALG_DWT,
        INV_ALG_LSB,
        INV_CHIP_DATE,
        INV_CHIP_TIME,
        INV_LENS_EYE,
        INV_LENS_XRAY,
        DET_FILE,
        DET_CLIP,
        DET_COPY,
        IDOK.0,
        IDCANCEL.0,
    ]
    .into_iter()
    .chain(POS_BASE..POS_BASE + 6)
    .chain(CHIP_BASE..CHIP_BASE + 4)
    .chain(VIS_PRESET_BASE..VIS_PRESET_BASE + 4)
    .chain(INV_STR_BASE..INV_STR_BASE + 3)
    .collect();
    let edits = [
        VIS_PATTERN,
        VIS_ANGLE,
        VIS_STEP_X,
        VIS_STEP_Y,
        INV_PAYLOAD,
        INV_KEY,
        DET_KEY,
        DET_OUT,
    ];
    modal_shell::install(h, &edits, &[], &buttons)?;
    modal_shell::segments::register(
        h,
        &[
            &[TAB_VIS, TAB_INV, TAB_DET],
            &[INV_STR_BASE, INV_STR_BASE + 1, INV_STR_BASE + 2],
            &[INV_LENS_EYE, INV_LENS_XRAY],
        ],
    )?;

    let s = &session.value;
    for (id, lim, val) in [
        (VIS_PATTERN, 256, s.pattern.clone()),
        (VIS_ANGLE, 8, s.angle.to_string()),
        (VIS_STEP_X, 12, s.step[0].to_string()),
        (VIS_STEP_Y, 12, s.step[1].to_string()),
        (INV_PAYLOAD, 256, s.invisible.pattern.clone()),
        (INV_KEY, 128, s.invisible.key.clone()),
        (DET_KEY, 128, s.invisible.key.clone()),
    ] {
        SendDlgItemMessageW(h, id, 0x00C5, WPARAM(lim), LPARAM(0));
        label(h, id, &val)?;
    }
    session.size_slider = Some(RangeSlider::create_dlu(
        h,
        [16, 198, 90, 11],
        VIS_SIZE_SLIDER,
        8,
        96,
        i32::from(s.size),
        modal_shell::BG_CARD,
    )?);
    session.opacity_slider = Some(RangeSlider::create_dlu(
        h,
        [114, 198, 90, 11],
        VIS_OPACITY_SLIDER,
        5,
        80,
        i32::from(s.opacity),
        modal_shell::BG_CARD,
    )?);
    let _ = modal_shell::field::set_unit(h, VIS_ANGLE, modal_shell::field::Unit::Deg);
    let _ = modal_shell::field::set_unit(h, VIS_STEP_X, modal_shell::field::Unit::Px);
    let _ = modal_shell::field::set_unit(h, VIS_STEP_Y, modal_shell::field::Unit::Px);
    inv::init_detector(h)?;
    let freq = s.invisible.algorithm != otter_core::invisible_watermark::Algorithm::Lsb;
    for sid in INV_STR_BASE..INV_STR_BASE + 3 {
        if let Ok(btn) = GetDlgItem(Some(h), sid) {
            let _ = EnableWindow(btn, freq);
        }
    }
    sync_slider_labels(h, s);
    apply_tab(h, session);
    Ok(())
}

unsafe fn sync_tab_controls(h: HWND, s: &Session<'_>) {
    sync_visibility(h, s.tab, s.value.position == 0);
    if let Some(sl) = &s.size_slider {
        sl.set_visible(s.tab == 0);
    }
    if let Some(sl) = &s.opacity_slider {
        sl.set_visible(s.tab == 0);
    }
}

unsafe fn apply_tab(h: HWND, s: &Session<'_>) {
    sync_tab_controls(h, s);
    modal_shell::present_atomic(h);
}

unsafe fn refresh_preview(h: HWND, s: &Session<'_>) {
    if s.tab == 1 {
        let (status, psnr) =
            inv::lens_labels(&s.preview, s.value.invisible.enabled, s.valid, s.xray);
        let _ = label(h, INV_LENS_STATUS, &status);
        let _ = label(h, INV_PSNR, &psnr);
    }
    if let Ok(v) = GetDlgItem(Some(h), PREVIEW_BOX) {
        let _ = InvalidateRect(Some(v), None, false);
    }
}

unsafe fn poll_preview(h: HWND, s: &mut Session<'_>) {
    if s.tab == 1 {
        s.preview.enable_diagnostic();
    }
    if s.preview.poll() {
        SetTimer(Some(h), 33, 30, None);
    }
    refresh_preview(h, s);
}

unsafe fn read_draft(
    h: HWND,
    current: &Mark,
    sz: Option<&RangeSlider>,
    op: Option<&RangeSlider>,
) -> Option<Mark> {
    let mut next = current.clone();
    next.pattern = read_field(h, VIS_PATTERN);
    next.angle = read_field(h, VIS_ANGLE).trim().parse().ok()?;
    next.step = [
        read_field(h, VIS_STEP_X).trim().parse().ok()?,
        read_field(h, VIS_STEP_Y).trim().parse().ok()?,
    ];
    if let Some(sl) = sz {
        next.size = sl.value().clamp(8, 96) as u8;
    }
    if let Some(sl) = op {
        next.opacity = sl.value().clamp(5, 80) as u8;
    }
    next.invisible.pattern = read_field(h, INV_PAYLOAD);
    next.invisible.key = read_field(h, INV_KEY);
    next.valid().then_some(next)
}

unsafe fn draw_control(item: &DRAWITEMSTRUCT, s: &Session<'_>) -> bool {
    let id = item.CtlID as i32;
    let (style, bg) = match id {
        _ if id == IDOK.0 => (Style::Primary, modal_shell::BG_FOOTER),
        _ if id == IDCANCEL.0 => (Style::Ghost, modal_shell::BG_FOOTER),
        TAB_VIS => (
            Style::Segment { active: s.tab == 0 },
            modal_shell::BG_HEADER,
        ),
        TAB_INV => (
            Style::Segment { active: s.tab == 1 },
            modal_shell::BG_HEADER,
        ),
        TAB_DET => (
            Style::Segment { active: s.tab == 2 },
            modal_shell::BG_HEADER,
        ),
        VIS_SWITCH => (
            Style::SwitchCard {
                on: s.value.enabled,
                note: text("watermark-visible-note"),
            },
            modal_shell::BG_CARD,
        ),
        INV_SWITCH => (
            Style::SwitchCard {
                on: s.value.invisible.enabled,
                note: text("watermark-invisible-note"),
            },
            modal_shell::BG_CARD,
        ),
        VIS_COLOR_BTN => (
            Style::Swatch {
                rgb: s.value.rgb,
                active: !VIS_PRESETS.contains(&s.value.rgb),
            },
            modal_shell::BG_CARD,
        ),
        id if (VIS_PRESET_BASE..VIS_PRESET_BASE + 4).contains(&id) => {
            let rgb = VIS_PRESETS[(id - VIS_PRESET_BASE) as usize];
            (
                Style::Swatch {
                    rgb,
                    active: rgb == s.value.rgb,
                },
                modal_shell::BG_CARD,
            )
        }
        id if (POS_BASE..POS_BASE + 6).contains(&id) => (
            Style::Pill {
                active: i32::from(s.value.position) == id - POS_BASE,
            },
            modal_shell::BG_CARD,
        ),
        id if (CHIP_BASE..CHIP_BASE + 4).contains(&id)
            || matches!(id, INV_CHIP_DATE | INV_CHIP_TIME) =>
        {
            (Style::Chip, modal_shell::BG_CARD)
        }
        INV_ALG_DCT | INV_ALG_DWT | INV_ALG_LSB => {
            let index = (id - INV_ALG_DCT) as usize;
            let (detail, badge, tone) = [
                ("watermark-dct-detail", "watermark-dct-badge", 0xD9FF38),
                ("watermark-dwt-detail", "watermark-dwt-badge", 0x7DD3FC),
                ("watermark-lsb-detail", "watermark-lsb-badge", 0xFBBF24),
            ][index];
            (
                Style::Algorithm {
                    active: s.value.invisible.algorithm.index() == index,
                    detail: text(detail),
                    badge: text(badge),
                    tone,
                },
                modal_shell::BG_CARD,
            )
        }
        id if (INV_STR_BASE..INV_STR_BASE + 3).contains(&id) => (
            Style::Segment {
                active: s.value.invisible.strength.index() == (id - INV_STR_BASE) as usize,
            },
            modal_shell::BG_CARD,
        ),
        INV_LENS_EYE => (Style::Segment { active: !s.xray }, modal_shell::BG_CARD),
        INV_LENS_XRAY => (Style::Segment { active: s.xray }, modal_shell::BG_CARD),
        _ => return inv::draw_detector_button(item),
    };
    modal_shell::controls::draw(item, style, bg);
    true
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let ptr = GetWindowLongPtrW(h, USER) as *mut Session;
    let (tab, tile) = if ptr.is_null() {
        (0, true)
    } else {
        ((*ptr).tab, (*ptr).value.position == 0)
    };
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        let dc = windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut _);
        let divs: &[[i32; 3]] = if tab == 0 && tile {
            &[[16, 211, 188]]
        } else {
            &[]
        };
        modal_shell::paint_surface_with_dividers(
            h,
            dc,
            cards_for_tab(tab, tile),
            divs,
            Some(FOOTER_Y),
        );
        return 1;
    }
    if let Some(res) =
        modal_shell::handle_chrome(h, msg, wp, lp, cards_for_tab(tab, tile), Some(FOOTER_Y))
    {
        return res;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
        let session = &mut *(lp.0 as *mut Session);
        if let Err(e) = init(h, session) {
            session.error = Some(e);
            let _ = EndDialog(h, 0);
        } else {
            session.ready = true;
            session.preview.mark(&session.value, session.resolve);
            poll_preview(h, session);
        }
        return 1;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        return 0;
    }
    if ptr.is_null() {
        return 0;
    }
    let id = (wp.0 & 0xFFFF) as i32;
    let notify = ((wp.0 >> 16) & 0xFFFF) as u16;
    if msg == WM_COMMAND && (*ptr).ready && matches!(id, DET_FILE | DET_CLIP | DET_COPY) {
        // The native picker pumps messages. Do not retain a mutable Session
        // reference across it, or deliver a selection to a destroyed dialog.
        use crate::desktop::watermark_detector::{pick_image_file, Input};
        if id == DET_COPY {
            (*ptr).detector.copy(h);
        } else if (*ptr).detector.begin_selection() {
            let key = read_field(h, DET_KEY);
            let input = if id == DET_FILE {
                pick_image_file(h).map(Input::File)
            } else {
                Some(Input::clipboard())
            };
            if GetWindowLongPtrW(h, USER) == ptr as isize {
                (*ptr).detector.complete_selection(h, input, key);
            }
        }
        return 1;
    }
    let s = &mut *ptr;
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        if item.CtlID as i32 == PREVIEW_BOX {
            use crate::desktop::export::preview_surface::lens::Outcome;
            let shown = if s.tab == 1 && s.xray && s.value.invisible.enabled {
                match &s.preview.diagnostic {
                    Some(Outcome::Ready { residual, .. }) => Some(residual),
                    _ => None,
                }
            } else {
                s.preview.thumbnail.as_ref()
            };
            dialog_controls::skin::preview(item, shown.filter(|_| s.valid));
            return 1;
        }
        if draw_control(item, s) {
            return 1;
        }
    }

    if msg == WM_TIMER && wp.0 == inv::DETECTOR_TIMER {
        s.detector.poll(h);
        return 1;
    }
    if msg == WM_TIMER && wp.0 == 33 {
        if !s.preview.poll() {
            let _ = KillTimer(Some(h), 33);
        }
        refresh_preview(h, s);
        return 1;
    }
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == IDCANCEL.0) {
        let _ = EndDialog(h, 0);
        return 1;
    }
    if msg == WM_COMMAND && id == IDOK.0 {
        if let Some(valid_mark) = read_draft(
            h,
            &s.value,
            s.size_slider.as_ref(),
            s.opacity_slider.as_ref(),
        ) {
            s.value = valid_mark;
            let _ = EndDialog(h, 1);
        } else {
            let _ = label(h, ERR_LABEL, text("watermark-invalid"));
        }
        return 1;
    }
    if msg == WM_COMMAND && s.ready {
        if matches!(id, TAB_VIS | TAB_INV | TAB_DET) {
            s.tab = (id - TAB_VIS) as u8;
            sync_tab_controls(h, s);
            poll_preview(h, s);
            modal_shell::present_atomic(h);
            return 1;
        }
        if id == VIS_SWITCH {
            s.value.enabled = !s.value.enabled;
        } else if (POS_BASE..POS_BASE + 6).contains(&id) {
            s.value.position = (id - POS_BASE) as u8;
            sync_tab_controls(h, s);
        } else if (CHIP_BASE..CHIP_BASE + 4).contains(&id) {
            inv::insert_token(h, VIS_PATTERN, TOKENS[(id - CHIP_BASE) as usize]);
        } else if (VIS_PRESET_BASE..VIS_PRESET_BASE + 4).contains(&id) {
            s.value.rgb = VIS_PRESETS[(id - VIS_PRESET_BASE) as usize];
        } else if id == VIS_COLOR_BTN {
            let [_, r, g, b] = s.value.rgb.to_be_bytes();
            let mut anchor = RECT::default();
            if let Ok(btn) = GetDlgItem(Some(h), VIS_COLOR_BTN) {
                let _ = GetWindowRect(btn, &mut anchor);
            }
            if let Some(Color(nr, ng, nb)) =
                color_dialog::choose_anchored(h, Color(r, g, b), anchor)
            {
                s.value.rgb = (u32::from(nr) << 16) | (u32::from(ng) << 8) | u32::from(nb);
            }
        } else if notify == SLIDER_CHANGED && matches!(id, VIS_SIZE_SLIDER | VIS_OPACITY_SLIDER) {
            if let Some(sl) = &s.size_slider {
                s.value.size = sl.value() as u8;
            }
            if let Some(sl) = &s.opacity_slider {
                s.value.opacity = sl.value() as u8;
            }
            sync_slider_labels(h, &s.value);
        } else if !inv::handle_subtab_command(h, id, &mut s.value, &mut s.xray)
            && !matches!(
                id,
                VIS_PATTERN | VIS_ANGLE | VIS_STEP_X | VIS_STEP_Y | INV_PAYLOAD | INV_KEY
            )
        {
            return 0;
        }

        let draft = read_draft(
            h,
            &s.value,
            s.size_slider.as_ref(),
            s.opacity_slider.as_ref(),
        );
        s.valid = draft.is_some();
        if let Some(valid_mark) = draft {
            s.value = valid_mark;
            let _ = label(h, ERR_LABEL, "");
            s.preview.mark(&s.value, s.resolve);
            poll_preview(h, s);
        } else {
            refresh_preview(h, s);
        }
        if notify != EN_CHANGE as u16 && notify != SLIDER_CHANGED {
            modal_shell::present_atomic(h);
        }
        return 1;
    }
    0
}

pub(super) unsafe fn choose(
    owner: HWND,
    current: &Mark,
    preview: super::worker::Preview,
    resolve: &dyn Fn() -> Option<String>,
) -> Result<Option<Mark>> {
    let mut session = Session {
        preview,
        resolve,
        size_slider: None,
        opacity_slider: None,
        tab: if !current.enabled && current.invisible.enabled {
            1
        } else {
            0
        },
        xray: false,
        detector: Default::default(),
        ready: false,
        valid: true,
        value: current.clone(),
        error: None,
    };
    let result = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&mut session as *mut _ as isize),
    );
    if let Some(e) = session.error {
        return Err(e);
    }
    match result {
        -1 => Err(windows::core::Error::from_win32()),
        1 => Ok(Some(session.value)),
        _ => Ok(None),
    }
}

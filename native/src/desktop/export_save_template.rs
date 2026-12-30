//! The left cards may grow; neither the dialog nor the preview is sized by their contents.
use crate::desktop::modal_slider::RangeSlider;
use windows::{
    core::Result,
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

pub(super) const FMT_PNG: i32 = 101;
pub(super) const FMT_JPEG: i32 = 102;
pub(super) const FMT_WEBP_LOSSLESS: i32 = 103;
pub(super) const FMT_WEBP_LOSSY: i32 = 104;
pub(super) const QUALITY_ID: i32 = 105;
pub(super) const BROWSE_ID: i32 = 106;
pub(super) const DIR_EDIT_ID: i32 = 107;
pub(super) const FILE_EDIT_ID: i32 = 108;

pub(super) const QUALITY_LABEL_ID: i32 = 200;
pub(super) const STATUS_LABEL_ID: i32 = 201;
pub(super) const DIR_LABEL_ID: i32 = 203;
pub(super) const FILE_LABEL_ID: i32 = 204;

pub(super) const PREVIEW_ID: i32 = 310;
pub(super) const SPLIT_LABEL_ID: i32 = 320;
pub(super) const SPLIT_COMBO_ID: i32 = 321;

pub(super) const WM_VIS_SWITCH: i32 = 330;
pub(super) const WM_INV_SWITCH: i32 = 331;
pub(super) const PREVIEW_BEFORE: i32 = 332;
pub(super) const PREVIEW_AFTER: i32 = 333;
pub(super) const WM_CONFIG_BTN: i32 = 334;
pub(super) const WM_LSB_HINT: i32 = 335;
pub(super) const PREVIEW_HEADING: i32 = 351;
pub(super) const FORMAT_LABEL: i32 = 352;
pub(super) const FORMAT_TAG: i32 = 353;
pub(super) const QUALITY_VALUE: i32 = 354;
pub(super) const PREVIEW_EXTENT: i32 = 355;
pub(super) const OVERWRITE_ID: i32 = 356;

pub(super) const MODAL_W: i32 = 384;
pub(super) const FOOTER_Y: i32 = 227;
pub(super) const BODY_TOP: i32 = 30;
pub(super) const ORIGINAL_DRAFT: i32 = 357;
pub(super) const DEST_H: i32 = 45;
pub(super) const BODY_GAP: i32 = 6;
pub(super) const ACTION_H: i32 = 16;
pub(super) const BEAUTIFY_HEADER_H: i32 = ACTION_H + 2 * 5;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct LayoutFlags {
    pub zoom_height: i32,
    pub lossy: bool,
    pub beautify: bool,
    pub custom_bg: bool,
    pub lsb_hint: bool,
    pub long: bool,
}

pub(super) struct CardLayout {
    pub cards: [[i32; 4]; 5],
    pub dividers: [[i32; 3]; 2],
    pub footer_y: i32,
    pub max_scroll: i32,
    pub beautify_y: i32,
    pub wm_y: i32,
    pub dest_y: i32,
}

pub(super) fn compute(flags: LayoutFlags) -> CardLayout {
    compute_at(flags, FOOTER_Y)
}

pub(super) fn compute_at(flags: LayoutFlags, footer_y: i32) -> CardLayout {
    let c1_h = (if flags.lossy { 68 } else { 40 }) + flags.zoom_height;
    let beautify_y = BODY_TOP + c1_h + 5;
    let c2_h = BEAUTIFY_HEADER_H
        + if flags.beautify {
            super::beautify::BODY_H
        } else {
            0
        };
    let wm_y = beautify_y + c2_h + 5;
    let c3_h = if flags.lsb_hint { 50 } else { 25 };
    let dest_y = footer_y - BODY_GAP - DEST_H;
    let options_h = c3_h + if flags.long { 19 } else { 0 };
    let preview_h = footer_y - BODY_TOP - BODY_GAP;
    CardLayout {
        cards: [
            [8, BODY_TOP, 204, c1_h],
            [8, beautify_y, 204, c2_h],
            [8, wm_y, 204, options_h],
            [218, BODY_TOP, 158, preview_h],
            [8, dest_y, 204, DEST_H],
        ],
        dividers: [
            if flags.beautify {
                [16, beautify_y + BEAUTIFY_HEADER_H, 188]
            } else {
                [0, 0, 0]
            },
            if flags.long {
                [16, wm_y + c3_h, 188]
            } else {
                [0; 3]
            },
        ],
        footer_y,
        max_scroll: (wm_y + options_h + BODY_GAP - dest_y).max(0),
        beautify_y,
        wm_y,
        dest_y,
    }
}

pub(super) unsafe fn place_dlu(hwnd: HWND, id: i32, x: i32, y: i32, w: i32, h: i32, vis: bool) {
    let Ok(ctl) = GetDlgItem(Some(hwnd), id) else {
        return;
    };
    place_hwnd_dlu(hwnd, ctl, x, y, w, h, vis);
}

pub(super) unsafe fn place_hwnd_dlu(
    modal: HWND,
    ctl: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    vis: bool,
) {
    if !vis {
        // Inactive accordion rows are positioned when they become visible.
        crate::desktop::modal_shell::set_child_visible_quiet(ctl, false);
        return;
    }
    let mut rc = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let cur_vis = (GetWindowLongPtrW(ctl, GWL_STYLE) & WS_VISIBLE.0 as isize) != 0;
    let vis_flag = if cur_vis {
        SET_WINDOW_POS_FLAGS(0)
    } else {
        SWP_SHOWWINDOW
    };
    let mut client = RECT::default();
    if MapDialogRect(modal, &mut rc).is_ok() && GetClientRect(modal, &mut client).is_ok() {
        // Horizontal DLUs depend on font metrics. Scale both columns to the fixed DIP width.
        rc.left = column(client.right, x);
        rc.right = column(client.right, x + w);
        let _ = SetWindowPos(
            ctl,
            None,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS | vis_flag,
        );
    } else if vis_flag.0 != 0 {
        crate::desktop::modal_shell::set_child_visible_quiet(ctl, vis);
    }
}

pub(super) fn column(width: i32, x: i32) -> i32 {
    (width * x + MODAL_W / 2) / MODAL_W
}

pub(super) unsafe fn apply_accordion(
    hwnd: HWND,
    flags: LayoutFlags,
    footer_y: i32,
    quality_slider: Option<&RangeSlider>,
    beautify: &super::beautify::Controls,
) -> CardLayout {
    let geom = compute_at(flags, footer_y);
    // Card 1: conditional quality row
    place_dlu(hwnd, FORMAT_LABEL, 16, 35, 62, 11, true);
    place_dlu(hwnd, FORMAT_TAG, 80, 35, 124, 11, true);
    for (id, x, w) in [
        (FMT_PNG, 17, 38),
        (FMT_JPEG, 57, 40),
        (FMT_WEBP_LOSSY, 99, 40),
        (FMT_WEBP_LOSSLESS, 141, 62),
    ] {
        place_dlu(hwnd, id, x, 49, w, 15, true);
    }
    place_dlu(hwnd, QUALITY_LABEL_ID, 16, 70, 128, 11, flags.lossy);
    place_dlu(hwnd, QUALITY_VALUE, 148, 70, 56, 11, flags.lossy);
    if let Some(sl) = quality_slider {
        place_hwnd_dlu(hwnd, sl.hwnd(), 16, 82, 188, 11, flags.lossy);
        sl.set_visible(flags.lossy);
    }

    // Card 2: collapsible beautify controls
    beautify.relayout(hwnd, geom.beautify_y, flags.beautify, flags.custom_bg);

    // Card 3: dual watermark switches + configure chip + conditional LSB-lossy note
    let wy = geom.wm_y;
    place_dlu(hwnd, WM_VIS_SWITCH, 16, wy + 5, 61, 15, true);
    place_dlu(hwnd, WM_INV_SWITCH, 80, wy + 5, 75, 15, true);
    place_dlu(hwnd, WM_CONFIG_BTN, 158, wy + 5, 46, 15, true);
    place_dlu(hwnd, WM_LSB_HINT, 16, wy + 23, 188, 23, flags.lsb_hint);

    // Card 4: destination file & folder (+ optional long PNG split)
    let dy = geom.dest_y;
    place_dlu(hwnd, FILE_LABEL_ID, 0, 0, 0, 0, false);
    place_dlu(hwnd, FILE_EDIT_ID, 16, dy + 5, 188, 16, true);
    place_dlu(hwnd, DIR_LABEL_ID, 0, 0, 0, 0, false);
    place_dlu(hwnd, DIR_EDIT_ID, 16, dy + 24, 138, 16, true);
    place_dlu(hwnd, BROWSE_ID, 158, dy + 24, 46, ACTION_H, true);
    if flags.long {
        let split_y = wy + if flags.lsb_hint { 50 } else { 25 };
        place_dlu(hwnd, SPLIT_LABEL_ID, 16, split_y + 3, 136, 12, true);
        place_dlu(hwnd, SPLIT_COMBO_ID, 156, split_y + 1, 48, 80, true);
    }
    place_dlu(hwnd, ORIGINAL_DRAFT, 300, 51, 67, 14, flags.beautify);
    geom
}

pub(super) unsafe fn place_fixed(hwnd: HWND, fy: i32) {
    use crate::desktop::modal_shell::{CLOSE_ID, TITLE_ID};
    place_dlu(hwnd, i32::from(TITLE_ID), 2, 2, 344, 20, true);
    place_dlu(hwnd, i32::from(CLOSE_ID), 360, 4, 16, 16, true);
    place_dlu(hwnd, PREVIEW_HEADING, 226, 53, 73, 12, true);
    place_dlu(hwnd, PREVIEW_AFTER, 226, 34, 69, 14, true);
    place_dlu(hwnd, PREVIEW_BEFORE, 298, 34, 69, 14, true);
    place_dlu(hwnd, PREVIEW_ID, 226, 68, 142, (fy - 92).max(1), true);
    place_dlu(hwnd, PREVIEW_EXTENT, 226, fy - 20, 70, 12, true);
    place_dlu(hwnd, OVERWRITE_ID, 298, fy - 22, 70, 14, true);
    place_dlu(hwnd, STATUS_LABEL_ID, 8, fy + 5, 232, 18, true);
    place_dlu(hwnd, IDCANCEL.0, 246, fy + 5, 56, 18, true);
    place_dlu(hwnd, IDOK.0, 308, fy + 5, 68, 18, true);
}

pub(super) fn active_format_id(fmt: crate::desktop::export::codec::Format) -> i32 {
    use crate::desktop::export::codec::Format;
    match fmt {
        Format::Png => FMT_PNG,
        Format::Jpeg(_) => FMT_JPEG,
        Format::WebpLossless => FMT_WEBP_LOSSLESS,
        Format::WebpLossy(_) => FMT_WEBP_LOSSY,
    }
}

pub(super) unsafe fn draw_button(
    item: &windows::Win32::UI::Controls::DRAWITEMSTRUCT,
    panel: &super::Panel,
) -> bool {
    use crate::desktop::modal_shell::{self, controls::Style};
    let id = item.CtlID as i32;
    let (style, bg) = match id {
        _ if id == IDOK.0 => (Style::Primary, modal_shell::BG_FOOTER),
        _ if id == IDCANCEL.0 => (Style::Ghost, modal_shell::BG_FOOTER),
        BROWSE_ID | ORIGINAL_DRAFT => (Style::Ghost, modal_shell::BG_CARD),
        FMT_PNG | FMT_JPEG | FMT_WEBP_LOSSLESS | FMT_WEBP_LOSSY => (
            Style::Segment {
                active: id == active_format_id(panel.preview.desired),
            },
            modal_shell::BG_CARD,
        ),
        PREVIEW_BEFORE => (
            Style::Segment {
                active: panel.before,
            },
            modal_shell::BG_CARD,
        ),
        PREVIEW_AFTER => (
            Style::Segment {
                active: !panel.before,
            },
            modal_shell::BG_CARD,
        ),
        WM_VIS_SWITCH => (
            Style::InlineSwitch {
                on: panel.mark.enabled,
            },
            modal_shell::BG_CARD,
        ),
        WM_INV_SWITCH => (
            Style::InlineSwitch {
                on: panel.mark.invisible.enabled,
            },
            modal_shell::BG_CARD,
        ),
        WM_CONFIG_BTN => (Style::Chip, modal_shell::BG_CARD),
        super::remember::ID => (
            Style::Pill {
                active: panel.remember.active(),
            },
            modal_shell::BG_CARD,
        ),
        _ => {
            let Some(bs) = panel.beautify.style_for(id) else {
                return false;
            };
            (bs, modal_shell::BG_CARD)
        }
    };
    modal_shell::controls::draw_export(item, style, bg);
    true
}

pub(super) unsafe fn init_dialog(hwnd: HWND, panel: &mut super::Panel) -> Result<()> {
    use crate::desktop::modal_shell;
    crate::desktop::capture_protection::inherit(GetWindow(hwnd, GW_OWNER)?, hwnd)?;
    panel.footer.bind(hwnd)?;
    panel.viewport.resize(hwnd, None)?;
    panel.zoom.create(hwnd)?;
    let buttons: Vec<i32> = [
        FMT_PNG,
        FMT_JPEG,
        FMT_WEBP_LOSSLESS,
        FMT_WEBP_LOSSY,
        WM_VIS_SWITCH,
        WM_INV_SWITCH,
        WM_CONFIG_BTN,
        BROWSE_ID,
        ORIGINAL_DRAFT,
        PREVIEW_BEFORE,
        PREVIEW_AFTER,
        IDOK.0,
        IDCANCEL.0,
    ]
    .into_iter()
    .chain(super::beautify::Controls::button_ids())
    .chain(std::iter::once(super::remember::ID))
    .chain(
        [
            super::zoom::ORIGINAL,
            super::zoom::CURRENT,
            super::zoom::GRID,
        ]
        .into_iter()
        .filter(|_| panel.zoom.height() != 0),
    )
    .collect();
    let combos: &[i32] = if panel.long { &[SPLIT_COMBO_ID] } else { &[] };
    modal_shell::install(hwnd, &[DIR_EDIT_ID, FILE_EDIT_ID], combos, &buttons)?;
    use super::beautify::{HEADER_BASE as H, RATIO_BASE as R};
    modal_shell::segments::register(
        hwnd,
        &[
            &[FMT_PNG, FMT_JPEG, FMT_WEBP_LOSSY, FMT_WEBP_LOSSLESS],
            &[PREVIEW_AFTER, PREVIEW_BEFORE],
            &[R, R + 1, R + 2, R + 3, R + 4],
            &[H, H + 1, H + 2],
        ],
    )?;
    for edit_id in [DIR_EDIT_ID, FILE_EDIT_ID] {
        if let Ok(edit) = GetDlgItem(Some(hwnd), edit_id) {
            SendMessageW(
                edit,
                0x00C5,
                Some(WPARAM(super::PATH_LIMIT)),
                Some(LPARAM(0)),
            );
        }
    }
    super::split::initialize(hwnd)?;
    panel.slider = Some(RangeSlider::create_dlu(
        hwnd,
        [16, 82, 188, 11],
        QUALITY_ID,
        1,
        100,
        i32::from(panel.quality),
        modal_shell::BG_CARD,
    )?);
    panel.beautify.initialize(hwnd)?;
    super::template::install_checkbox(hwnd)?;
    super::scroll::install(hwnd)?;
    super::label(hwnd, QUALITY_VALUE, &format!("{}%", panel.quality))?;
    super::sync_invisible_label(hwnd, &panel.mark)?;

    let dir_str = panel.default_dir.to_string_lossy().into_owned();
    super::label(hwnd, DIR_EDIT_ID, &dir_str)?;
    let initial_file =
        super::unique_filename(&panel.default_dir, &panel.stem, panel.preview.desired.ext());
    super::label(hwnd, FILE_EDIT_ID, &initial_file)?;
    super::sync_layout(hwnd, panel)?;
    Ok(())
}

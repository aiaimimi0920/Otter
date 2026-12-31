//! Region-only local board. The rule belongs to this sheet, not the pen
//! document or the ordinary Live publisher. Closing the sheet revokes it.
use super::*;
use crate::capture_wgc::live::region_frame::{confirmation_boundary, Stamp};
#[path = "whiteboard_region_output.rs"]
mod output;
// No menu entry: the candidate has only a synthetic loopback transport owner.
#[allow(dead_code)]
#[path = "whiteboard_region_receiver.rs"]
mod receiver;
#[path = "whiteboard_region_stream.rs"]
pub(super) mod stream;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_region_tests.rs"]
mod tests;
#[derive(Default)]
enum ReceiverSlot {
    #[default]
    Unbound,
    Active(std::net::TcpStream),
    Retired,
}
impl ReceiverSlot {
    fn is_unbound(&self) -> bool {
        matches!(self, Self::Unbound)
    }
    fn is_active(&self) -> bool {
        matches!(self, Self::Active(_))
    }
    fn retire(&mut self) {
        if let Self::Active(socket) = std::mem::replace(self, Self::Retired) {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}
struct Rule {
    rect: RECT,
    after: i64,
    document: crate::editor::DocumentStamp,
    receiver: RefCell<ReceiverSlot>,
}
pub(super) struct Panel {
    pub(super) stream: RefCell<stream::Stream>,
    pub(super) selection: Stamp,
    marking: Cell<bool>,
    anchor: Cell<Option<(i32, i32)>>,
    rect: Cell<Option<RECT>>,
    painted: Cell<bool>,
    rule: RefCell<Option<std::rc::Rc<Rule>>>,
    labels: [Vec<u16>; 3],
}
impl Panel {
    fn new(selection: Stamp) -> Self {
        Self {
            stream: Default::default(),
            selection,
            marking: Cell::new(false),
            anchor: Cell::new(None),
            rect: Cell::new(None),
            painted: Cell::new(false),
            rule: Default::default(),
            labels: [
                "board-region-mark",
                "board-region-confirm",
                "board-region-revoke",
            ]
            .map(|k| crate::ui_text::text(k).encode_utf16().collect()),
        }
    }
    fn revoke(&self) {
        self.invalidate_edit();
        self.marking.set(false);
        self.anchor.set(None);
        self.rect.set(None);
        self.painted.set(false);
    }
    fn begin(&self, board: &Board) {
        self.revoke();
        board.ink.borrow_mut().editor.cancel();
        self.marking.set(true);
    }
    fn confirm(&self, board: &Board, time: Option<i64>) {
        self.invalidate_edit();
        let (Some(rect), Some(after)) = (self.rect.get(), time) else {
            return;
        };
        let ink = board.ink.borrow();
        if !self.painted.get()
            || self.anchor.get().is_some()
            || ink.editor.draft().is_some()
            || board.closed.get()
            || board.pass.get().is_some()
            || board.bounds != self.selection.screen()
            || !output::valid_rect(board.bounds, rect)
            || after < self.selection.captured_100ns()
        {
            return;
        }
        self.marking.set(false);
        self.rule.replace(Some(std::rc::Rc::new(Rule {
            rect,
            after,
            document: ink.editor.document_stamp(),
            receiver: Default::default(),
        })));
    }
    fn command(&self, board: &Board, index: usize) {
        match index {
            0 => self.begin(board),
            1 => self.confirm(board, confirmation_boundary().ok()),
            _ => self.revoke(),
        }
    }
    pub(super) fn key(&self, board: &Board, key: usize, lp: LPARAM) -> bool {
        let i = match key {
            0x4d => 0,
            13 => 1,
            0x58 => 2,
            _ => return false,
        };
        if lp.0 & (1 << 30) == 0 {
            self.command(board, i);
        }
        true
    }
    fn edge(w: i32, i: usize) -> i32 {
        w * [0, 25, 80, 100][i] / 100
    }
    pub(super) fn pointer(&self, board: &Board, msg: u32, wp: WPARAM, x: i16, y: i16) -> bool {
        let (w, h) = (
            board.bounds.right - board.bounds.left,
            board.bounds.bottom - board.bounds.top,
        );
        let (x, y) = (i32::from(x), i32::from(y));
        if (h - 64..h - 32).contains(&y) && (0..w).contains(&x) {
            if self.anchor.take().is_some() {
                self.rect.set(None);
                self.painted.set(false);
            }
            if msg == WM_LBUTTONDOWN {
                let i = (0..3).find(|i| x < Self::edge(w, i + 1)).unwrap_or(2);
                self.command(board, i);
            }
            return true;
        }
        if !self.marking.get() {
            return false;
        }
        if !(0..w).contains(&x) || !(0..h - 64).contains(&y) {
            self.anchor.set(None);
            self.rect.set(None);
            self.painted.set(false);
            return true;
        }
        if msg == WM_LBUTTONDOWN {
            self.anchor.set(Some((x, y)));
            self.rect.set(None);
            self.painted.set(false);
        } else if let Some((a, b)) = self.anchor.get() {
            self.painted.set(false);
            if msg == WM_MOUSEMOVE && wp.0 & 1 == 0 {
                self.anchor.set(None);
                self.rect.set(None);
            } else {
                self.rect.set(((a, b) != (x, y)).then_some(RECT {
                    left: a.min(x),
                    top: b.min(y),
                    right: a.max(x) + 1,
                    bottom: b.max(y) + 1,
                }));
                if msg == WM_LBUTTONUP {
                    self.anchor.set(None);
                }
            }
        }
        true
    }
    pub(super) fn presented(&self) {
        self.painted
            .set(self.rect.get().is_some() && self.anchor.get().is_none());
    }
    pub(super) fn invalidate_edit(&self) {
        self.stream.borrow_mut().clear();
        if let Some(rule) = self.rule.borrow_mut().take() {
            rule.receiver.borrow_mut().retire();
        }
    }
    pub(super) unsafe fn draw(
        &self,
        t: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        bar: &toolbar::Bar,
        bounds: RECT,
    ) {
        let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        if let Some(r) = self.rect.get() {
            let rect = D2D_RECT_F {
                left: r.left as _,
                top: r.top as _,
                right: r.right as _,
                bottom: r.bottom as _,
            };
            brush.SetColor(&D2D1_COLOR_F {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            });
            t.FillRectangle(&rect, brush);
            brush.SetColor(&D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            });
            t.DrawRectangle(&rect, brush, 1., None);
        }
        for i in 0..3 {
            let rect = D2D_RECT_F {
                left: Self::edge(w, i) as _,
                right: Self::edge(w, i + 1) as _,
                top: (h - 64) as _,
                bottom: (h - 32) as _,
            };
            let active = if i == 0 {
                self.marking.get()
            } else {
                i == 1 && self.rule.borrow().is_some()
            };
            brush.SetColor(&D2D1_COLOR_F {
                r: 0.1,
                g: if active { 0.36 } else { 0.12 },
                b: 0.2,
                a: 1.,
            });
            t.FillRectangle(&rect, brush);
            brush.SetColor(&D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            });
            t.DrawText(
                &self.labels[i],
                &bar.format,
                &rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
pub(in crate::desktop) unsafe fn open(
    owner: HWND,
    source: crate::live_frames::Observer<crate::live_texture::Texture>,
) {
    let Some(stamp) = source
        .latest()
        .and_then(|f| f.resource.region_capture().cloned())
    else {
        return;
    };
    let bounds = stamp.screen();
    if !(640..=32767).contains(&bounds.right.saturating_sub(bounds.left))
        || !(128..=32767).contains(&bounds.bottom.saturating_sub(bounds.top))
    {
        return;
    }
    let mut board = Board::new(bounds);
    let panel = Panel::new(stamp);
    panel.stream.borrow_mut().source = Some(source);
    board.region = Some(panel);
    DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&board as *const _ as isize),
    );
}

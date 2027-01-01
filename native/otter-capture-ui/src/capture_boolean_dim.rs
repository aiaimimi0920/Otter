//! Lazy layered dim window and canonical selector-local HRGN publication.
use super::boolean_paint::OwnedGdi;
use super::*;
use otter_core::capture_boolean_region::{gap_rows, EvaluatedRegion};
use std::rc::Rc;

unsafe fn spans_rgn(spans: &[RECT]) -> Option<OwnedGdi> {
    let (hdr, stride) = (
        std::mem::size_of::<RGNDATAHEADER>(),
        std::mem::size_of::<RECT>(),
    );
    let bytes = hdr + spans.len() * stride;
    let mut buf = vec![0u32; bytes.div_ceil(4)];
    let data = buf.as_mut_ptr().cast::<RGNDATA>();
    let rects = buf.as_mut_ptr().cast::<u8>().add(hdr).cast::<RECT>();
    std::ptr::copy_nonoverlapping(spans.as_ptr(), rects, spans.len());
    (*data).rdh = RGNDATAHEADER {
        dwSize: hdr as u32,
        iType: RDH_RECTANGLES,
        nCount: spans.len() as u32,
        nRgnSize: (spans.len() * stride) as u32,
        rcBound: spans.iter().skip(1).fold(spans[0], |a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        }),
    };
    let rgn = ExtCreateRegion(None, bytes as u32, data);
    (!rgn.is_invalid()).then_some(OwnedGdi(rgn.into()))
}

unsafe fn sync_dim(input: HWND, state: &Selection, eval: &EvaluatedRegion) -> Result<()> {
    let dim = state.dim.get();
    let mut client = RECT::default();
    GetClientRect(input, &mut client)?;
    let rows = dim_rects(eval, client);
    let guard = if rows.is_empty() {
        let empty = CreateRectRgn(0, 0, 0, 0);
        (!empty.is_invalid()).then(|| OwnedGdi(empty.into()))
    } else {
        spans_rgn(&rows)
    }
    .ok_or_else(Error::from_win32)?;
    if SetWindowRgn(dim, Some(HRGN(guard.0 .0)), true) == 0 {
        return Err(Error::from_win32());
    }
    std::mem::forget(guard);
    if IsWindowVisible(input).as_bool() && !IsWindowVisible(dim).as_bool() {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        SetWindowPos(dim, Some(state.outline.get()), 0, 0, 0, 0, flags)?;
    }
    Ok(())
}

fn dim_rects(eval: &EvaluatedRegion, client: RECT) -> Vec<RECT> {
    let Some([l, t, r, b]) = eval.outer_bounds else {
        return vec![client];
    };
    let mut rows = Vec::new();
    let mut add = |left, top, right, bottom| {
        if left < right && top < bottom {
            rows.push(RECT {
                left,
                top,
                right,
                bottom,
            });
        }
    };
    add(0, 0, client.right, t);
    // Serialize the complement in disjoint, top-to-bottom/left-to-right bands.
    let valid = gap_rows(eval, ((r - l) as u32, (b - t) as u32), |ys, gaps| {
        let (top, bottom) = (t + ys.start as i32, t + ys.end as i32);
        add(0, top, l, bottom);
        for g in gaps {
            add(l + g.start as i32, top, l + g.end as i32, bottom);
        }
        add(r, top, client.right, bottom);
        true
    });
    debug_assert!(valid, "selector evaluates only canonical spans");
    add(0, b, client.right, client.bottom);
    rows
}

pub(super) unsafe fn refresh(hwnd: HWND, state: &Selection) {
    let updated = {
        let mut c = state.boolean.borrow_mut();
        let eval = c.region.evaluate(c.draft(&state.model.get()));
        if c.preview.as_deref() != Some(&eval) {
            let eval = Rc::new(eval);
            c.preview = Some(eval.clone());
            Some(eval)
        } else {
            None
        }
    };
    if let Some(eval) = updated {
        if let Err(error) = ensure_dim(hwnd, state).and_then(|_| sync_dim(hwnd, state, &eval)) {
            eprintln!("native-capture-boolean-dim: {error}");
            state.failed.set(true);
            state.done.set(true);
        }
    }
    state.redraw();
}

unsafe fn ensure_dim(input: HWND, state: &Selection) -> Result<()> {
    if !state.dim.get().is_invalid() {
        return Ok(());
    }
    let mut bounds = RECT::default();
    GetWindowRect(input, &mut bounds)?;
    let dim = Window(CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
        w!("Otter.Native.ReleaseRegion"),
        w!(""),
        WS_POPUP,
        bounds.left,
        bounds.top,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
        Some(input),
        None,
        Some(GetModuleHandleW(None)?.into()),
        Some(std::ptr::from_ref(state).cast()),
    )?);
    SetPropW(dim.0, NON_RUDE, Some(HANDLE(1usize as *mut _)))?;
    SetWindowDisplayAffinity(dim.0, WDA_EXCLUDEFROMCAPTURE)?;
    SetLayeredWindowAttributes(dim.0, COLORREF(0), 115, LWA_ALPHA)?;
    state.dim.set(dim.0);
    std::mem::forget(dim);
    Ok(())
}

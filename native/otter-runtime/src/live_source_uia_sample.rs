//! Exact UIA property/Pattern reads; no Invoke execution/value writes, no truncation presented as exact, and no password reads.
use super::*;
use ring::digest::{digest, SHA256};
use serde_json::Value;
fn text(value: BSTR, limit: usize) -> Result<Option<String>> {
    if value.len() > limit * 2 {
        return Err(Error::from(E_BOUNDS));
    }
    let value = String::from_utf16(&value).map_err(|_| Error::from(E_INVALIDARG))?;
    if value.chars().count() > limit {
        return Err(Error::from(E_BOUNDS));
    }
    Ok((!value.is_empty()).then_some(value))
}
pub(super) struct Identity {
    kind: UIA_CONTROLTYPE_ID,
    automation_id: Option<String>,
}
impl Identity {
    pub(super) unsafe fn read(e: &IUIAutomationElement) -> Result<Self> {
        // Retain the original 400-character ancestor-label admission limit to avoid reading another property version in a second RPC.
        let automation_id = text(e.CurrentAutomationId()?, 400)?;
        Ok(Self {
            kind: e.CurrentControlType()?,
            automation_id,
        })
    }

    pub(super) fn label(&self) -> String {
        format!(
            "{}:{}",
            self.kind.0,
            self.automation_id.as_deref().unwrap_or("")
        )
    }
}
unsafe fn available(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Result<bool> {
    bool::try_from(&e.GetCurrentPropertyValue(id)?)
}
pub(super) unsafe fn read(
    e: &IUIAutomationElement,
    identity: Identity,
    ancestors: Vec<String>,
    root: RECT,
    is_root: bool,
) -> Result<Option<Sample>> {
    let kind = identity.kind;
    let name = match kind {
        v if v == UIA_ProgressBarControlTypeId => "ProgressBar",
        v if v == UIA_ButtonControlTypeId => "Button",
        v if v == UIA_TextControlTypeId => "Text",
        v if v == UIA_CheckBoxControlTypeId => "CheckBox",
        v if v == UIA_SliderControlTypeId => "Slider",
        v if v == UIA_EditControlTypeId => "Edit",
        v if v == UIA_WindowControlTypeId => "Window",
        _ if is_root => "Window",
        _ => return Ok(None),
    };
    let locator = Locator {
        automation_id: identity.automation_id,
        name: text(e.CurrentName()?, 512)?,
        control_type: name.into(),
        ancestor_path: ancestors,
        runtime_id: None,
    };
    if !is_root && locator.automation_id.is_none() && locator.name.is_none() {
        return Ok(None);
    }
    let id = if is_root {
        "uia:source".into()
    } else {
        let stable = otter_core::json_obj_lit! {
            "automationId" => locator.automation_id.as_deref(),
            "name" => if locator.automation_id.is_none() { locator.name.as_deref() } else { None },
            "controlType" => locator.control_type.as_str(),
            "ancestorPath" => locator.ancestor_path.as_slice(),
        };
        let hash = digest(
            &SHA256,
            &otter_core::json_utf8::to_vec(&stable).map_err(|_| Error::from(E_FAIL))?,
        );
        format!(
            "uia:{}",
            hash.as_ref()[..12]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    };
    let value = values(e, &locator, root).map_err(|_| "uia_property_unreadable".to_owned());
    Ok(Some(Sample { id, locator, value }))
}
unsafe fn values(e: &IUIAutomationElement, locator: &Locator, root: RECT) -> Result<Value> {
    let rect = e.CurrentBoundingRectangle()?;
    let width = f64::from(root.right - root.left);
    let height = f64::from(root.bottom - root.top);
    if width <= 0. || height <= 0. {
        return Err(Error::from(E_INVALIDARG));
    }
    let mut map = otter_core::json_map_lit! {
        "enabled" => e.CurrentIsEnabled()?.as_bool(),
        "offscreen" => e.CurrentIsOffscreen()?.as_bool(),
        "focused" => e.CurrentHasKeyboardFocus()?.as_bool(),
        "anchor" => otter_core::json_obj_lit! {
            "coordinateSpace" => "source_window",
            "screenBounds" => otter_core::json_obj_lit! {
                "x" => rect.left,
                "y" => rect.top,
                "width" => rect.right - rect.left,
                "height" => rect.bottom - rect.top,
            },
            "normalizedBounds" => otter_core::json_obj_lit! {
                "x" => ((f64::from(rect.left) - f64::from(root.left)) / width).clamp(0., 1.),
                "y" => ((f64::from(rect.top) - f64::from(root.top)) / height).clamp(0., 1.),
                "width" => (f64::from(rect.right - rect.left) / width).clamp(0., 1.),
                "height" => (f64::from(rect.bottom - rect.top) / height).clamp(0., 1.),
            },
        },
    };
    let mut patterns = Vec::new();
    if available(e, UIA_IsInvokePatternAvailablePropertyId)? {
        patterns.push("invoke");
    }
    if available(e, UIA_IsRangeValuePatternAvailablePropertyId)? {
        let p: IUIAutomationRangeValuePattern = e.GetCurrentPatternAs(UIA_RangeValuePatternId)?;
        let (current, minimum, maximum) =
            (p.CurrentValue()?, p.CurrentMinimum()?, p.CurrentMaximum()?);
        if [current, minimum, maximum].iter().any(|n| !n.is_finite()) {
            return Err(Error::from(E_INVALIDARG));
        }
        otter_core::btree::put_json(
            &mut map,
            "rangeValue",
            otter_core::json_obj_lit! {
                "value" => current,
                "minimum" => minimum,
                "maximum" => maximum,
                "readOnly" => p.CurrentIsReadOnly()?.as_bool(),
            },
        );
        patterns.push("range_value");
    }
    if available(e, UIA_IsValuePatternAvailablePropertyId)? {
        let p: IUIAutomationValuePattern = e.GetCurrentPatternAs(UIA_ValuePatternId)?;
        otter_core::btree::put_json(
            &mut map,
            "value",
            otter_core::json_obj_lit! {
                "text" => text(p.CurrentValue()?, 4096)?.unwrap_or_default(),
                "readOnly" => p.CurrentIsReadOnly()?.as_bool(),
            },
        );
        patterns.push("value");
    }
    if available(e, UIA_IsTogglePatternAvailablePropertyId)? {
        let p: IUIAutomationTogglePattern = e.GetCurrentPatternAs(UIA_TogglePatternId)?;
        otter_core::btree::put_json(
            &mut map,
            "toggleState",
            (match p.CurrentToggleState()? {
                v if v == ToggleState_Off => "off",
                v if v == ToggleState_On => "on",
                v if v == ToggleState_Indeterminate => "indeterminate",
                _ => return Err(Error::from(E_INVALIDARG)),
            })
            .into(),
        );
        patterns.push("toggle");
    }
    if available(e, UIA_IsScrollPatternAvailablePropertyId)? {
        let p: IUIAutomationScrollPattern = e.GetCurrentPatternAs(UIA_ScrollPatternId)?;
        let (horizontal, vertical) = (
            p.CurrentHorizontalScrollPercent()?,
            p.CurrentVerticalScrollPercent()?,
        );
        if !horizontal.is_finite() || !vertical.is_finite() {
            return Err(Error::from(E_INVALIDARG));
        }
        otter_core::btree::put_json(
            &mut map,
            "scroll",
            otter_core::json_obj_lit! {
                "horizontalPercent" => horizontal,
                "verticalPercent" => vertical,
            },
        );
        patterns.push("scroll");
    }
    if locator.control_type == "Text" {
        otter_core::btree::put_json(&mut map, "text", locator.name.as_deref().into());
    }
    if locator.control_type == "Window" {
        otter_core::btree::put_json(&mut map, "title", locator.name.as_deref().into());
    }
    otter_core::btree::put_json(&mut map, "patterns", patterns.into());
    Ok(Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_uia_text_is_exact_and_rejects_invalid_utf16() {
        assert_eq!(text(BSTR::from("🦦"), 1).unwrap().as_deref(), Some("🦦"));
        assert_eq!(text(BSTR::from(""), 1).unwrap(), None);
        assert_eq!(text(BSTR::from("ab"), 1).unwrap_err().code(), E_BOUNDS);
        assert_eq!(
            text(BSTR::from_wide(&[0xd800]), 1).unwrap_err().code(),
            E_INVALIDARG
        );
        assert_eq!(
            text(BSTR::from_wide(&[0]), 1).unwrap().as_deref(),
            Some("\0")
        );
    }
}

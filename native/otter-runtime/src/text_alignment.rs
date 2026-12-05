//! Horizontal and vertical text alignment models for plain text, text boxes, and callout bubbles.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlignH {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlignH {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn next(self) -> Self {
        match self {
            Self::Left => Self::Center,
            Self::Center => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "left" => Some(Self::Left),
            "center" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlignV {
    #[default]
    Top,
    Middle,
    Bottom,
}

impl TextAlignV {
    pub const ALL: [Self; 3] = [Self::Top, Self::Middle, Self::Bottom];

    pub fn next(self) -> Self {
        match self {
            Self::Top => Self::Middle,
            Self::Middle => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Middle => "middle",
            Self::Bottom => "bottom",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "top" => Some(Self::Top),
            "middle" => Some(Self::Middle),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

//! Per-library copy shared by both views. Groups have a separate controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Page {
    History,
    Recycle,
    Favorites,
}

impl Page {
    pub fn flyout(lib: usize) -> Self {
        match lib {
            0 => Self::History,
            1 => Self::Recycle,
            2 => Self::Favorites,
            _ => unreachable!("groups use their own view"),
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::History => "capture-history-title",
            Self::Recycle => "library-recycle-bin",
            Self::Favorites => "library-favorites",
        }
    }
    pub fn search(self) -> &'static str {
        match self {
            Self::History => "library-search-history",
            Self::Recycle => "library-search-recycle",
            Self::Favorites => "library-search-favorites",
        }
    }
    pub fn empty(self, filtered: bool) -> &'static str {
        if filtered {
            return "library-no-matches";
        }
        match self {
            Self::History => "library-no-history",
            Self::Recycle => "library-no-recycle",
            Self::Favorites => "library-no-favorites",
        }
    }
    pub fn open_tip(self) -> &'static str {
        match self {
            Self::History => "library-open-history",
            Self::Recycle => "library-open-recycle",
            Self::Favorites => "library-open-favorites",
        }
    }
    pub fn batch(self) -> &'static str {
        match self {
            Self::History => "tray-files",
            Self::Recycle => "library-delete-forever",
            Self::Favorites => "library-remove-selected",
        }
    }
    pub fn paste(self) -> &'static str {
        match self {
            Self::Recycle => "library-restore-selected",
            _ => "library-pin-selected",
        }
    }
}

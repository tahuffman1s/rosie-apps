//! Keymap types, defaults and edits.

use std::collections::BTreeMap;
use std::fmt;

pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_LONG_PRESS_MS: u32 = 600;
pub const DEFAULT_DOUBLE_PRESS_MS: u32 = 0;

/// Physical keys, by stable name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogicalKey {
    PageBack,
    PageForward,
    Home,
    Menu,
    Back,
    Enter,
    Power,
}

impl LogicalKey {
    pub const ALL: [LogicalKey; 7] = [
        LogicalKey::PageBack,
        LogicalKey::PageForward,
        LogicalKey::Home,
        LogicalKey::Menu,
        LogicalKey::Back,
        LogicalKey::Enter,
        LogicalKey::Power,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LogicalKey::PageBack => "page_back",
            LogicalKey::PageForward => "page_forward",
            LogicalKey::Home => "home",
            LogicalKey::Menu => "menu",
            LogicalKey::Back => "back",
            LogicalKey::Enter => "enter",
            LogicalKey::Power => "power",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Short human label for the UI.
    pub fn label(self) -> &'static str {
        match self {
            LogicalKey::PageBack => "Page back",
            LogicalKey::PageForward => "Page forward",
            LogicalKey::Home => "Home",
            LogicalKey::Menu => "Menu",
            LogicalKey::Back => "Back",
            LogicalKey::Enter => "Enter",
            LogicalKey::Power => "Power",
        }
    }

    /// evdev codes that produce this key on eros.
    pub fn codes(self) -> &'static [u16] {
        match self {
            LogicalKey::PageBack => &[109, 115, 402],
            LogicalKey::PageForward => &[104, 403],
            LogicalKey::Home => &[114, 102],
            LogicalKey::Menu => &[139],
            LogicalKey::Back => &[158],
            LogicalKey::Enter => &[28],
            LogicalKey::Power => &[116],
        }
    }

    pub fn from_code(code: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.codes().contains(&code))
    }
}

impl fmt::Display for LogicalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PressKind {
    Short,
    Long,
    Double,
}

impl PressKind {
    pub const ALL: [PressKind; 3] = [PressKind::Short, PressKind::Long, PressKind::Double];

    pub fn name(self) -> &'static str {
        match self {
            PressKind::Short => "short",
            PressKind::Long => "long",
            PressKind::Double => "double",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }
}

impl PressKind {
    pub fn label(self) -> &'static str {
        match self {
            PressKind::Short => "Short press",
            PressKind::Long => "Long press",
            PressKind::Double => "Double press",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    None,
    NextPage,
    PrevPage,
    NextChapter,
    PrevChapter,
    Home,
    Menu,
    Back,
    Select,
    ToggleFrontlight,
    RefreshScreen,
    Sleep,
    OpenLibrary,
}

impl Action {
    pub const ALL: [Action; 13] = [
        Action::None,
        Action::NextPage,
        Action::PrevPage,
        Action::NextChapter,
        Action::PrevChapter,
        Action::Home,
        Action::Menu,
        Action::Back,
        Action::Select,
        Action::ToggleFrontlight,
        Action::RefreshScreen,
        Action::Sleep,
        Action::OpenLibrary,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Action::None => "none",
            Action::NextPage => "next_page",
            Action::PrevPage => "prev_page",
            Action::NextChapter => "next_chapter",
            Action::PrevChapter => "prev_chapter",
            Action::Home => "home",
            Action::Menu => "menu",
            Action::Back => "back",
            Action::Select => "select",
            Action::ToggleFrontlight => "toggle_frontlight",
            Action::RefreshScreen => "refresh_screen",
            Action::Sleep => "sleep",
            Action::OpenLibrary => "open_library",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == s)
    }

    /// Short human label for the UI.
    pub fn label(self) -> &'static str {
        match self {
            Action::None => "Nothing",
            Action::NextPage => "Next page",
            Action::PrevPage => "Previous page",
            Action::NextChapter => "Next chapter",
            Action::PrevChapter => "Previous chapter",
            Action::Home => "Home",
            Action::Menu => "Menu",
            Action::Back => "Back",
            Action::Select => "Select",
            Action::ToggleFrontlight => "Toggle frontlight",
            Action::RefreshScreen => "Refresh screen",
            Action::Sleep => "Sleep",
            Action::OpenLibrary => "Open library",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Where a key was pressed: reading a book, or anywhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Context {
    Reader,
    Ui,
}

impl Context {
    pub const ALL: [Context; 2] = [Context::Reader, Context::Ui];

    pub fn name(self) -> &'static str {
        match self {
            Context::Reader => "reader",
            Context::Ui => "ui",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Context::Reader => "Reading",
            Context::Ui => "Elsewhere",
        }
    }
}

pub type Bindings = BTreeMap<(LogicalKey, PressKind), Action>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    pub version: u32,
    pub long_press_ms: u32,
    /// 0 disables double press.
    pub double_press_ms: u32,
    pub reader: Bindings,
    pub ui: Bindings,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Keymap {
    /// Matches Rosie's behaviour today: page keys turn pages, Home/Back/Menu navigate,
    /// power sleeps. Long and double presses are unbound.
    pub fn defaults() -> Self {
        let mut m = Keymap {
            version: SCHEMA_VERSION,
            long_press_ms: DEFAULT_LONG_PRESS_MS,
            double_press_ms: DEFAULT_DOUBLE_PRESS_MS,
            reader: Bindings::new(),
            ui: Bindings::new(),
        };
        for ctx in Context::ALL {
            for (k, a) in [
                (LogicalKey::PageBack, Action::PrevPage),
                (LogicalKey::PageForward, Action::NextPage),
                (LogicalKey::Home, Action::Home),
                (LogicalKey::Menu, Action::Menu),
                (LogicalKey::Back, Action::Back),
                (LogicalKey::Enter, Action::Select),
                (LogicalKey::Power, Action::Sleep),
            ] {
                m.bindings_mut(ctx).insert((k, PressKind::Short), a);
            }
        }
        m
    }

    pub fn bindings(&self, ctx: Context) -> &Bindings {
        match ctx {
            Context::Reader => &self.reader,
            Context::Ui => &self.ui,
        }
    }

    pub fn bindings_mut(&mut self, ctx: Context) -> &mut Bindings {
        match ctx {
            Context::Reader => &mut self.reader,
            Context::Ui => &mut self.ui,
        }
    }

    /// Action for a press; unbound means `Action::None`.
    pub fn action(&self, ctx: Context, key: LogicalKey, kind: PressKind) -> Action {
        self.bindings(ctx)
            .get(&(key, kind))
            .copied()
            .unwrap_or(Action::None)
    }

    /// Whether a double press is bound for the key in this context (short presses
    /// must then wait out the double-press window).
    pub fn double_bound(&self, ctx: Context, key: LogicalKey) -> bool {
        self.double_press_ms > 0 && self.action(ctx, key, PressKind::Double) != Action::None
    }

    pub fn set(&mut self, ctx: Context, key: LogicalKey, kind: PressKind, action: Action) {
        let b = self.bindings_mut(ctx);
        if action == Action::None && Self::defaults().action(ctx, key, kind) == Action::None {
            b.remove(&(key, kind));
        } else {
            b.insert((key, kind), action);
        }
    }

    /// Restore one binding to its default.
    pub fn reset(&mut self, ctx: Context, key: LogicalKey, kind: PressKind) {
        let d = Self::defaults().action(ctx, key, kind);
        self.set(ctx, key, kind, d);
    }

    /// Swap the page keys (left-handed use) in every context.
    pub fn swap_page_keys(&mut self) {
        for ctx in Context::ALL {
            for kind in PressKind::ALL {
                let a = self.action(ctx, LogicalKey::PageBack, kind);
                let b = self.action(ctx, LogicalKey::PageForward, kind);
                self.set(ctx, LogicalKey::PageBack, kind, b);
                self.set(ctx, LogicalKey::PageForward, kind, a);
            }
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::defaults()
    }
}

/// Settings edit errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeError(pub String);

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn check_long_press(ms: u32) -> Result<(), RangeError> {
    if (200..=3000).contains(&ms) {
        Ok(())
    } else {
        Err(RangeError(format!(
            "long_press_ms must be 200..3000, got {ms}"
        )))
    }
}

pub fn check_double_press(ms: u32) -> Result<(), RangeError> {
    if ms == 0 || (100..=1000).contains(&ms) {
        Ok(())
    } else {
        Err(RangeError(format!(
            "double_press_ms must be 0 (off) or 100..1000, got {ms}"
        )))
    }
}

impl Keymap {
    pub fn set_long_press_ms(&mut self, ms: u32) -> Result<(), RangeError> {
        check_long_press(ms)?;
        self.long_press_ms = ms;
        Ok(())
    }

    pub fn set_double_press_ms(&mut self, ms: u32) -> Result<(), RangeError> {
        check_double_press(ms)?;
        self.double_press_ms = ms;
        Ok(())
    }
}

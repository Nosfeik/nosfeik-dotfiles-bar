//! Keyboard translation with libxkbcommon, fed by core X events.
//!
//! The keymap is compiled from the root window's `_XKB_RULES_NAMES` (what
//! `setxkbmap` sets), and each event's modifier/group state is applied with
//! `update_mask`, so no libxcb connection is needed.

use xkbcommon::xkb;

use super::element::KeyPress;

pub const XK_HOME: u32 = 0xff50;
pub const XK_END: u32 = 0xff57;
pub const XK_DELETE: u32 = 0xffff;

pub struct Keyboard {
    ctx: xkb::Context,
    state: Option<xkb::State>,
}

/// A translated key: the contract-level `KeyPress` plus the raw keysym for
/// editing keys the contract has no variant for (Home, End, Delete).
pub struct Key {
    pub press: KeyPress,
    pub sym: u32,
}

impl Keyboard {
    pub fn new() -> Self {
        Self { ctx: xkb::Context::new(xkb::CONTEXT_NO_FLAGS), state: None }
    }

    /// (Re)compile the keymap. `names` = rules, model, layout, variant, options.
    pub fn load(&mut self, names: &[String]) {
        let g = |i: usize| names.get(i).cloned().unwrap_or_default();
        let options = Some(g(4)).filter(|s| !s.is_empty());
        let km = xkb::Keymap::new_from_names(&self.ctx, &g(0), &g(1), &g(2), &g(3), options, xkb::KEYMAP_COMPILE_NO_FLAGS)
            .or_else(|| xkb::Keymap::new_from_names(&self.ctx, "", "", "", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS));
        self.state = km.map(|km| xkb::State::new(&km));
    }

    pub fn is_loaded(&self) -> bool {
        self.state.is_some()
    }

    /// Translate a core KeyPress (`detail`, `state`).
    pub fn translate(&mut self, keycode: u8, mask: u16) -> Key {
        let Some(st) = self.state.as_mut() else {
            return Key { press: KeyPress::Other, sym: 0 };
        };
        let mods = (mask & 0xff) as u32;
        let lock = mods & (0x02 | 0x10); // Lock, Mod2 (NumLock)
        let group = ((mask >> 13) & 3) as u32;
        st.update_mask(mods & !lock, 0, lock, 0, 0, group);
        let kc = xkb::Keycode::new(keycode as u32);
        let sym = st.key_get_one_sym(kc).raw();
        let ctrl = mask & 0x04 != 0;
        let press = match sym {
            0xff1b => KeyPress::Escape,
            0xff0d | 0xff8d => KeyPress::Enter,
            0xff52 => KeyPress::Up,
            0xff54 => KeyPress::Down,
            0xff51 => KeyPress::Left,
            0xff53 => KeyPress::Right,
            0xfe20 => KeyPress::BackTab,
            0xff09 if mask & 0x01 != 0 => KeyPress::BackTab,
            0xff09 => KeyPress::Tab,
            // Emacs/readline list keys: Ctrl+N / Ctrl+P.
            0x6e | 0x4e if ctrl => KeyPress::Down,
            0x70 | 0x50 if ctrl => KeyPress::Up,
            0xff08 => KeyPress::Backspace,
            _ => {
                let s = st.key_get_utf8(kc);
                if !ctrl && !s.is_empty() && !s.chars().any(|c| c.is_control()) {
                    KeyPress::Char(s)
                } else {
                    KeyPress::Other
                }
            }
        };
        Key { press, sym }
    }
}

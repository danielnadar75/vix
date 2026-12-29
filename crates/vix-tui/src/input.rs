use crossterm::event::{Event, KeyEventKind, KeyModifiers, MouseEventKind};
use vix_core::{KeyCode, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiInput {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Paste(String),
    Resize { width: u16, height: u16 },
}

fn map_modifiers(mods: KeyModifiers) -> Modifiers {
    let mut modifiers = Modifiers::NONE;
    if mods.contains(KeyModifiers::SHIFT) {
        modifiers.shift = true;
    }
    if mods.contains(KeyModifiers::CONTROL) {
        modifiers.ctrl = true;
    }
    if mods.contains(KeyModifiers::ALT) {
        modifiers.alt = true;
    }
    if mods.contains(KeyModifiers::SUPER) {
        modifiers.super_key = true;
    }
    modifiers
}

fn map_mouse_button(btn: crossterm::event::MouseButton) -> MouseButton {
    match btn {
        crossterm::event::MouseButton::Left => MouseButton::Left,
        crossterm::event::MouseButton::Right => MouseButton::Right,
        crossterm::event::MouseButton::Middle => MouseButton::Middle,
    }
}

pub fn map_crossterm_event(event: Event) -> Option<TuiInput> {
    map_crossterm_event_with_kitty(event, true)
}

pub fn map_crossterm_event_with_kitty(event: Event, kitty_enabled: bool) -> Option<TuiInput> {
    match event {
        Event::Key(k) => {
            if !matches!(k.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                return None;
            }
            let mut modifiers = map_modifiers(k.modifiers);

            let code = match k.code {
                crossterm::event::KeyCode::Null | crossterm::event::KeyCode::Char('\0') => {
                    modifiers.ctrl = true;
                    KeyCode::Char(' ')
                }
                // Legacy non-CSI-u Unix terminals transmit Ctrl+\ as ASCII FS (0x1C).
                // On Unix, crossterm 0.29 decodes raw 0x1C as Ctrl+4 when Kitty CSI-u is not
                // active, so only normalize Ctrl+4 when `!kitty_enabled` to keep CSI-u Ctrl+4 distinct.
                crossterm::event::KeyCode::Char('\x1c') => {
                    modifiers.ctrl = true;
                    KeyCode::Char('\\')
                }
                // Legacy non-CSI-u terminals transmit Ctrl+^ as ASCII RS (0x1E).
                crossterm::event::KeyCode::Char('\x1e') => {
                    modifiers.ctrl = true;
                    KeyCode::Char('^')
                }
                crossterm::event::KeyCode::Char('4')
                    if !kitty_enabled
                        && modifiers.ctrl
                        && !modifiers.alt
                        && !modifiers.super_key
                        && !modifiers.shift =>
                {
                    KeyCode::Char('\\')
                }
                crossterm::event::KeyCode::Char(c) => KeyCode::Char(c),
                crossterm::event::KeyCode::Enter => KeyCode::Enter,
                crossterm::event::KeyCode::Esc => KeyCode::Esc,
                crossterm::event::KeyCode::Backspace => KeyCode::Backspace,
                crossterm::event::KeyCode::Delete => KeyCode::Delete,
                crossterm::event::KeyCode::Tab => KeyCode::Tab,
                crossterm::event::KeyCode::BackTab => KeyCode::BackTab,
                crossterm::event::KeyCode::Home => KeyCode::Home,
                crossterm::event::KeyCode::End => KeyCode::End,
                crossterm::event::KeyCode::PageUp => KeyCode::PageUp,
                crossterm::event::KeyCode::PageDown => KeyCode::PageDown,
                crossterm::event::KeyCode::Left => KeyCode::Left,
                crossterm::event::KeyCode::Right => KeyCode::Right,
                crossterm::event::KeyCode::Up => KeyCode::Up,
                crossterm::event::KeyCode::Down => KeyCode::Down,
                crossterm::event::KeyCode::F(n) => KeyCode::F(n),
                _ => return None,
            };
            Some(TuiInput::Key(KeyEvent::new(code, modifiers)))
        }
        Event::Mouse(m) => {
            let kind = match m.kind {
                MouseEventKind::Down(b) => MouseKind::Down(map_mouse_button(b)),
                MouseEventKind::Up(b) => MouseKind::Up(map_mouse_button(b)),
                MouseEventKind::Drag(b) => MouseKind::Drag(map_mouse_button(b)),
                MouseEventKind::ScrollUp => MouseKind::ScrollUp,
                MouseEventKind::ScrollDown => MouseKind::ScrollDown,
                MouseEventKind::Moved
                | MouseEventKind::ScrollLeft
                | MouseEventKind::ScrollRight => return None,
            };
            Some(TuiInput::Mouse(MouseEvent {
                kind,
                col: m.column,
                row: m.row,
                modifiers: map_modifiers(m.modifiers),
            }))
        }
        Event::Resize(width, height) => Some(TuiInput::Resize { width, height }),
        Event::Paste(text) => Some(TuiInput::Paste(text)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{
        Event, KeyCode as CTKeyCode, KeyEvent as CTKeyEvent, KeyEventKind, KeyModifiers,
    };
    use vix_core::{KeyCode, Modifiers};

    #[test]
    fn input_adapter_accepts_press_and_repeat_drops_release_and_preserves_modifiers() {
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Char('j'),
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::Char('j'))))
        );

        let mut repeat_event = CTKeyEvent::new(CTKeyCode::Char('j'), KeyModifiers::empty());
        repeat_event.kind = KeyEventKind::Repeat;
        assert_eq!(
            map_crossterm_event(Event::Key(repeat_event)),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::Char('j'))))
        );

        let mut release_event = CTKeyEvent::new(CTKeyCode::Char('j'), KeyModifiers::empty());
        release_event.kind = KeyEventKind::Release;
        assert_eq!(map_crossterm_event(Event::Key(release_event)), None);

        // Legacy terminals sending NUL (`KeyCode::Null` or `Char('\0')`) for Ctrl+Space
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Null,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char(' '),
                Modifiers::CTRL
            )))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Char('\0'),
                KeyModifiers::CONTROL
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char(' '),
                Modifiers::CTRL
            )))
        );

        // Legacy Unix terminals sending FS (0x1C) for Ctrl+\
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Char('\x1c'),
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('\\'),
                Modifiers::CTRL
            )))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Char('\x1c'),
                KeyModifiers::CONTROL
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('\\'),
                Modifiers::CTRL
            )))
        );
        // Explicit Ctrl+4 on CSI-u/Kitty terminals must NOT be aliased to Ctrl+\
        assert_eq!(
            map_crossterm_event_with_kitty(
                Event::Key(CTKeyEvent::new(CTKeyCode::Char('4'), KeyModifiers::CONTROL)),
                true
            ),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('4'),
                Modifiers::CTRL
            )))
        );
        // On legacy non-CSI-u Unix terminals, crossterm 0.29 decodes raw 0x1c (Ctrl+\) as Ctrl+4.
        assert_eq!(
            map_crossterm_event_with_kitty(
                Event::Key(CTKeyEvent::new(CTKeyCode::Char('4'), KeyModifiers::CONTROL)),
                false
            ),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('\\'),
                Modifiers::CTRL
            )))
        );

        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Char('h'),
                KeyModifiers::CONTROL
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('h'),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                }
            )))
        );

        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Delete,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::Delete)))
        );

        assert_eq!(
            map_crossterm_event(Event::Resize(120, 40)),
            Some(TuiInput::Resize {
                width: 120,
                height: 40
            })
        );

        // Test Home, End, BackTab
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::Home,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::Home)))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::End,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::End)))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::BackTab,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::BackTab)))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::PageUp,
                KeyModifiers::empty()
            ))),
            Some(TuiInput::Key(KeyEvent::plain(KeyCode::PageUp)))
        );
        assert_eq!(
            map_crossterm_event(Event::Key(CTKeyEvent::new(
                CTKeyCode::PageDown,
                KeyModifiers::SHIFT
            ))),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::PageDown,
                Modifiers::SHIFT
            )))
        );
    }

    #[test]
    fn input_adapter_accepts_paste_event() {
        let paste_text = "leader = \" \"\r\nrelative_number = true".to_string();
        assert_eq!(
            map_crossterm_event(Event::Paste(paste_text.clone())),
            Some(TuiInput::Paste(paste_text))
        );
    }

    #[test]
    fn input_adapter_maps_mouse_events_and_ignores_bare_moved() {
        use crossterm::event::{
            MouseButton as CTMouseButton, MouseEvent as CTMouseEvent, MouseEventKind,
        };

        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::Down(CTMouseButton::Left),
                column: 14,
                row: 7,
                modifiers: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            })),
            Some(TuiInput::Mouse(MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                col: 14,
                row: 7,
                modifiers: Modifiers {
                    shift: true,
                    ctrl: true,
                    alt: false,
                    super_key: false,
                },
            }))
        );

        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::Up(CTMouseButton::Right),
                column: 3,
                row: 9,
                modifiers: KeyModifiers::ALT,
            })),
            Some(TuiInput::Mouse(MouseEvent {
                kind: MouseKind::Up(MouseButton::Right),
                col: 3,
                row: 9,
                modifiers: Modifiers::ALT,
            }))
        );

        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::Drag(CTMouseButton::Middle),
                column: 5,
                row: 6,
                modifiers: KeyModifiers::SUPER,
            })),
            Some(TuiInput::Mouse(MouseEvent {
                kind: MouseKind::Drag(MouseButton::Middle),
                col: 5,
                row: 6,
                modifiers: Modifiers::SUPER,
            }))
        );

        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::ScrollUp,
                column: 20,
                row: 10,
                modifiers: KeyModifiers::empty(),
            })),
            Some(TuiInput::Mouse(MouseEvent {
                kind: MouseKind::ScrollUp,
                col: 20,
                row: 10,
                modifiers: Modifiers::NONE,
            }))
        );

        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 20,
                row: 10,
                modifiers: KeyModifiers::empty(),
            })),
            Some(TuiInput::Mouse(MouseEvent {
                kind: MouseKind::ScrollDown,
                col: 20,
                row: 10,
                modifiers: Modifiers::NONE,
            }))
        );

        // Bare Moved events are dropped to avoid useless redraw churn
        assert_eq!(
            map_crossterm_event(Event::Mouse(CTMouseEvent {
                kind: MouseEventKind::Moved,
                column: 21,
                row: 10,
                modifiers: KeyModifiers::empty(),
            })),
            None
        );
    }

    #[test]
    fn legacy_ctrl_caret_0x1e_maps_to_ctrl_caret() {
        assert_eq!(
            map_crossterm_event_with_kitty(
                Event::Key(CTKeyEvent::new(
                    CTKeyCode::Char('\x1e'),
                    KeyModifiers::empty()
                )),
                false
            ),
            Some(TuiInput::Key(KeyEvent::new(
                KeyCode::Char('^'),
                Modifiers::CTRL
            )))
        );
    }
}

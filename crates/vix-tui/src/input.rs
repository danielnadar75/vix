use crossterm::event::{Event, KeyEventKind};
use vix_core::{KeyCode, KeyEvent, Modifiers};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiInput {
    Key(KeyEvent),
    Paste(String),
    Resize { width: u16, height: u16 },
}

pub fn map_crossterm_event(event: Event) -> Option<TuiInput> {
    match event {
        Event::Key(k) => {
            if !matches!(k.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                return None;
            }
            let mut modifiers = Modifiers::NONE;
            if k.modifiers.contains(crossterm::event::KeyModifiers::SHIFT) {
                modifiers.shift = true;
            }
            if k.modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL)
            {
                modifiers.ctrl = true;
            }
            if k.modifiers.contains(crossterm::event::KeyModifiers::ALT) {
                modifiers.alt = true;
            }
            if k.modifiers.contains(crossterm::event::KeyModifiers::SUPER) {
                modifiers.super_key = true;
            }

            let code = match k.code {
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
}

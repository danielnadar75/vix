use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterContent {
    pub text: String,
    pub linewise: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRange {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub start_char: usize,
    pub end_char: usize,
}

#[derive(Default, Debug, Clone)]
pub struct Registers {
    unnamed: Option<RegisterContent>,
    named: HashMap<char, RegisterContent>,
    clipboard: Option<RegisterContent>,
}

impl Registers {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn write(
        &mut self,
        reg: Option<char>,
        text: impl Into<String>,
        linewise: bool,
    ) -> Option<String> {
        let text = text.into();
        self.unnamed = Some(RegisterContent {
            text: text.clone(),
            linewise,
        });

        if let Some(c) = reg {
            if c == '+' {
                self.clipboard = Some(RegisterContent {
                    text: text.clone(),
                    linewise,
                });
                return Some(text);
            } else if c.is_ascii_lowercase() {
                self.named.insert(c, RegisterContent { text, linewise });
            } else if c.is_ascii_uppercase() {
                let lower = c.to_ascii_lowercase();
                if let Some(existing) = self.named.get_mut(&lower) {
                    if existing.linewise || linewise {
                        if !existing.text.ends_with('\n') {
                            existing.text.push('\n');
                        }
                        existing.text.push_str(&text);
                        existing.linewise = true;
                    } else {
                        existing.text.push_str(&text);
                    }
                } else {
                    self.named.insert(lower, RegisterContent { text, linewise });
                }
            }
        }
        None
    }

    pub fn read(&self, reg: Option<char>) -> Option<&RegisterContent> {
        if let Some(c) = reg {
            if c == '+' {
                self.clipboard.as_ref()
            } else if c.is_ascii_lowercase() {
                self.named.get(&c)
            } else if c.is_ascii_uppercase() {
                self.named.get(&c.to_ascii_lowercase())
            } else {
                None
            }
        } else {
            self.unnamed.as_ref()
        }
    }

    pub fn set_unnamed(&mut self, text: impl Into<String>, linewise: bool) {
        self.write(None, text, linewise);
    }

    #[must_use]
    pub fn unnamed(&self) -> Option<&RegisterContent> {
        self.read(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_append_and_clipboard_registers() {
        let mut registers = Registers::new();

        assert_eq!(registers.write(Some('a'), "l1", true), None);
        assert_eq!(
            registers.read(Some('a')),
            Some(&RegisterContent {
                text: "l1".to_string(),
                linewise: true
            })
        );
        assert_eq!(
            registers.read(None),
            Some(&RegisterContent {
                text: "l1".to_string(),
                linewise: true
            })
        );

        assert_eq!(registers.write(Some('A'), "l2", true), None);
        assert_eq!(
            registers.read(Some('a')),
            Some(&RegisterContent {
                text: "l1\nl2".to_string(),
                linewise: true
            })
        );

        assert_eq!(registers.write(Some('b'), "hi", false), None);
        assert_eq!(registers.write(Some('B'), "!", false), None);
        assert_eq!(
            registers.read(Some('b')),
            Some(&RegisterContent {
                text: "hi!".to_string(),
                linewise: false
            })
        );

        assert_eq!(
            registers.write(Some('+'), "clip", false),
            Some("clip".to_string())
        );
        assert_eq!(
            registers.read(Some('+')),
            Some(&RegisterContent {
                text: "clip".to_string(),
                linewise: false
            })
        );
    }

    #[test]
    fn unnamed_register_stores_and_overwrites_charwise_and_linewise_content() {
        let mut registers = Registers::new();
        assert_eq!(registers.unnamed(), None);

        registers.set_unnamed("char text", false);
        assert_eq!(
            registers.unnamed(),
            Some(&RegisterContent {
                text: "char text".to_string(),
                linewise: false,
            })
        );

        registers.set_unnamed("line text\n", true);
        assert_eq!(
            registers.unnamed(),
            Some(&RegisterContent {
                text: "line text\n".to_string(),
                linewise: true,
            })
        );
    }
}

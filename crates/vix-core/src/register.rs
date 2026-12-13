#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterContent {
    pub text: String,
    pub linewise: bool,
}

#[derive(Default, Debug, Clone)]
pub struct Registers {
    unnamed: Option<RegisterContent>,
}

impl Registers {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_unnamed(&mut self, text: impl Into<String>, linewise: bool) {
        self.unnamed = Some(RegisterContent {
            text: text.into(),
            linewise,
        });
    }

    #[must_use]
    pub fn unnamed(&self) -> Option<&RegisterContent> {
        self.unnamed.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

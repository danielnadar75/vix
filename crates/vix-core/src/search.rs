use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::{Buffer, Cursor};

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Default)]
pub enum SearchDirection {
    #[default]
    Forward,
    Backward,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct SearchJump {
    pub match_idx: usize,
    pub line: usize,
    pub col: usize,
    pub wrapped: bool,
}

#[derive(Default, Debug, Clone)]
pub struct SearchState {
    pub query: String,
    pub input: String,
    pub direction: SearchDirection,
    pub active_direction: SearchDirection,
    pub matches: Vec<SearchMatch>,
    pub current_match: Option<usize>,
    pub highlighted: bool,
    pub pre_search_cursor: Cursor,
    pub whole_word: bool,
}

impl SearchState {
    #[must_use]
    pub fn find_all(buffer: &Buffer, pattern: &str) -> Vec<SearchMatch> {
        Self::find_all_with_options(buffer, pattern, false)
    }

    #[must_use]
    pub fn find_all_with_options(
        buffer: &Buffer,
        pattern: &str,
        whole_word: bool,
    ) -> Vec<SearchMatch> {
        if pattern.is_empty() {
            return Vec::new();
        }

        let is_word_grapheme = |g: &str| g.chars().any(|c| c.is_alphanumeric() || c == '_');

        let mut matches = Vec::new();
        for line_idx in 0..buffer.line_count() {
            let line = buffer.line_str(line_idx);
            if !line.contains(pattern) {
                continue;
            }

            let line_graphemes: Vec<&str> = line.graphemes(true).collect();
            let mut grapheme_offsets: Vec<usize> =
                line.grapheme_indices(true).map(|(idx, _)| idx).collect();
            grapheme_offsets.push(line.len());

            for (b_start, matched_str) in line.match_indices(pattern) {
                let b_end = b_start + matched_str.len();
                let start_col = match grapheme_offsets.binary_search(&b_start) {
                    Ok(c) => c,
                    Err(c) => c.saturating_sub(1),
                };
                let end_col = match grapheme_offsets.binary_search(&b_end) {
                    Ok(c) => c,
                    Err(c) => c,
                };
                let end_col = end_col.max(start_col + 1);

                if whole_word {
                    if start_col > 0
                        && line_graphemes
                            .get(start_col - 1)
                            .is_some_and(|g| is_word_grapheme(g))
                    {
                        continue;
                    }
                    if line_graphemes
                        .get(end_col)
                        .is_some_and(|g| is_word_grapheme(g))
                    {
                        continue;
                    }
                }

                matches.push(SearchMatch {
                    line: line_idx,
                    start_col,
                    end_col,
                });
            }
        }

        matches
    }

    fn clamp_current_match(&mut self) {
        if self.matches.is_empty() {
            self.current_match = None;
        } else if self
            .current_match
            .is_some_and(|idx| idx >= self.matches.len())
        {
            self.current_match = Some(self.matches.len() - 1);
        }
    }

    pub fn update_matches(&mut self, buffer: &Buffer, pattern: &str) {
        self.update_matches_with_options(buffer, pattern, false);
    }

    pub fn update_matches_with_options(
        &mut self,
        buffer: &Buffer,
        pattern: &str,
        whole_word: bool,
    ) {
        self.whole_word = whole_word;
        self.matches = Self::find_all_with_options(buffer, pattern, whole_word);
        self.clamp_current_match();
    }

    pub fn recompute_confirmed(&mut self, buffer: &Buffer) {
        if !self.highlighted {
            self.matches.clear();
            self.current_match = None;
            return;
        }
        self.matches = Self::find_all_with_options(buffer, &self.query, self.whole_word);
        self.clamp_current_match();
    }

    #[must_use]
    pub fn find_from(
        &self,
        line: usize,
        col: usize,
        dir: SearchDirection,
        inclusive: bool,
    ) -> Option<SearchJump> {
        if self.matches.is_empty() {
            return None;
        }

        match dir {
            SearchDirection::Forward => {
                let found = self.matches.iter().enumerate().find(|(_, m)| {
                    if inclusive {
                        (m.line > line) || (m.line == line && m.start_col >= col)
                    } else {
                        (m.line > line) || (m.line == line && m.start_col > col)
                    }
                });

                match found {
                    Some((idx, m)) => Some(SearchJump {
                        match_idx: idx,
                        line: m.line,
                        col: m.start_col,
                        wrapped: false,
                    }),
                    None => {
                        let m = &self.matches[0];
                        Some(SearchJump {
                            match_idx: 0,
                            line: m.line,
                            col: m.start_col,
                            wrapped: true,
                        })
                    }
                }
            }
            SearchDirection::Backward => {
                let found = self.matches.iter().enumerate().rfind(|(_, m)| {
                    if inclusive {
                        (m.line < line) || (m.line == line && m.start_col <= col)
                    } else {
                        (m.line < line) || (m.line == line && m.start_col < col)
                    }
                });

                match found {
                    Some((idx, m)) => Some(SearchJump {
                        match_idx: idx,
                        line: m.line,
                        col: m.start_col,
                        wrapped: false,
                    }),
                    None => {
                        let idx = self.matches.len() - 1;
                        let m = &self.matches[idx];
                        Some(SearchJump {
                            match_idx: idx,
                            line: m.line,
                            col: m.start_col,
                            wrapped: true,
                        })
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Buffer;

    #[test]
    fn find_all_computes_grapheme_columns_across_unicode_and_multiple_matches() {
        let buffer = Buffer::from_text("a界foo界foo\nfoo", None);
        let matches = SearchState::find_all(&buffer, "foo");
        assert_eq!(
            matches,
            vec![
                SearchMatch {
                    line: 0,
                    start_col: 2,
                    end_col: 5,
                },
                SearchMatch {
                    line: 0,
                    start_col: 6,
                    end_col: 9,
                },
                SearchMatch {
                    line: 1,
                    start_col: 0,
                    end_col: 3,
                },
            ]
        );

        // Empty pattern returns vec![].
        assert_eq!(SearchState::find_all(&buffer, ""), vec![]);
    }

    #[test]
    fn find_all_with_combining_characters_and_empty_lines() {
        let buffer = Buffer::from_text("\ne\u{301} foo\n\nbar", None);
        let matches = SearchState::find_all(&buffer, "foo");
        assert_eq!(
            matches,
            vec![SearchMatch {
                line: 1,
                start_col: 2,
                end_col: 5,
            }]
        );

        // Search for combining mark character itself
        let accent_matches = SearchState::find_all(&buffer, "e");
        assert_eq!(
            accent_matches,
            vec![SearchMatch {
                line: 1,
                start_col: 0,
                end_col: 1,
            }]
        );
    }

    #[test]
    fn find_from_handles_forward_backward_inclusive_exclusive_and_wrap() {
        let buffer = Buffer::from_text("a界foo界foo\nfoo", None);
        let mut search = SearchState::default();
        search.update_matches(&buffer, "foo");

        // Forward inclusive from (0, 2) -> idx 0, wrapped: false
        assert_eq!(
            search.find_from(0, 2, SearchDirection::Forward, true),
            Some(SearchJump {
                match_idx: 0,
                line: 0,
                col: 2,
                wrapped: false,
            })
        );

        // Forward exclusive from (0, 2) -> idx 1 (0, 6), wrapped: false
        assert_eq!(
            search.find_from(0, 2, SearchDirection::Forward, false),
            Some(SearchJump {
                match_idx: 1,
                line: 0,
                col: 6,
                wrapped: false,
            })
        );

        // Forward exclusive from (1, 0) -> idx 0 (0, 2), wrapped: true!
        assert_eq!(
            search.find_from(1, 0, SearchDirection::Forward, false),
            Some(SearchJump {
                match_idx: 0,
                line: 0,
                col: 2,
                wrapped: true,
            })
        );

        // Backward exclusive from (0, 2) -> idx 2 (1, 0), wrapped: true!
        assert_eq!(
            search.find_from(0, 2, SearchDirection::Backward, false),
            Some(SearchJump {
                match_idx: 2,
                line: 1,
                col: 0,
                wrapped: true,
            })
        );

        // Backward inclusive from (0, 6) -> idx 1 (0, 6), wrapped: false
        assert_eq!(
            search.find_from(0, 6, SearchDirection::Backward, true),
            Some(SearchJump {
                match_idx: 1,
                line: 0,
                col: 6,
                wrapped: false,
            })
        );
    }

    #[test]
    fn find_from_empty_and_single_match() {
        let empty_search = SearchState::default();
        assert_eq!(
            empty_search.find_from(0, 0, SearchDirection::Forward, true),
            None
        );

        let buffer = Buffer::from_text("single match", None);
        let mut search = SearchState::default();
        search.update_matches(&buffer, "match");
        assert_eq!(search.matches.len(), 1);

        // Inclusive from match start -> wrapped: false
        assert_eq!(
            search.find_from(0, 7, SearchDirection::Forward, true),
            Some(SearchJump {
                match_idx: 0,
                line: 0,
                col: 7,
                wrapped: false,
            })
        );

        // Exclusive from match start -> wraps to self with wrapped: true
        assert_eq!(
            search.find_from(0, 7, SearchDirection::Forward, false),
            Some(SearchJump {
                match_idx: 0,
                line: 0,
                col: 7,
                wrapped: true,
            })
        );

        // Backward exclusive from match start -> wraps to self with wrapped: true
        assert_eq!(
            search.find_from(0, 7, SearchDirection::Backward, false),
            Some(SearchJump {
                match_idx: 0,
                line: 0,
                col: 7,
                wrapped: true,
            })
        );
    }

    #[test]
    fn search_direction_serde_roundtrip() {
        let serialized = serde_json::to_string(&SearchDirection::Forward).unwrap();
        let deserialized: SearchDirection = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized, SearchDirection::Forward);

        let serialized_back = serde_json::to_string(&SearchDirection::Backward).unwrap();
        let deserialized_back: SearchDirection = serde_json::from_str(&serialized_back).unwrap();
        assert_eq!(deserialized_back, SearchDirection::Backward);
    }

    #[test]
    fn recompute_confirmed_handles_highlighting_and_clamping() {
        let buffer = Buffer::from_text("one two one", None);
        let mut search = SearchState {
            query: "one".to_string(),
            highlighted: true,
            current_match: Some(5),
            ..Default::default()
        };

        search.recompute_confirmed(&buffer);
        assert_eq!(search.matches.len(), 2);
        // current_match clamped to max index 1
        assert_eq!(search.current_match, Some(1));

        search.highlighted = false;
        search.recompute_confirmed(&buffer);
        assert!(search.matches.is_empty());
        assert_eq!(search.current_match, None);
    }

    #[test]
    fn find_all_with_options_whole_word_matches_and_excludes_subwords() {
        let buffer = Buffer::from_text("id next_id valid id, (id) id_end id", None);
        // Substring finds 7 occurrences:
        // "id" at 0..2, "next_id" at 8..10, "valid" at 14..16, "id," at 17..19, "(id)" at 23..25, "id_end" at 26..28, "id" at 33..35
        // Wait, let's verify indices:
        // "id " (0..2)
        // "next_id " (8..10)
        // "valid " (14..16)
        // "id, " (17..19)
        // "(id) " (23..25)
        // "id_end " (26..28)
        // "id" (33..35)
        let substring_matches = SearchState::find_all_with_options(&buffer, "id", false);
        assert_eq!(substring_matches.len(), 7);

        // Whole-word matches:
        // "id", "id,", "(id)", and trailing "id".
        // Excludes: "next_id" (preceded by '_'), "valid" (preceded by 'l'), "id_end" (followed by '_')
        let whole_matches = SearchState::find_all_with_options(&buffer, "id", true);
        assert_eq!(whole_matches.len(), 4);
        assert_eq!(whole_matches[0].start_col, 0);
        assert_eq!(whole_matches[0].end_col, 2);
        assert_eq!(whole_matches[1].start_col, 17);
        assert_eq!(whole_matches[1].end_col, 19);
        assert_eq!(whole_matches[2].start_col, 22);
        assert_eq!(whole_matches[2].end_col, 24);
        assert_eq!(whole_matches[3].start_col, 33);
        assert_eq!(whole_matches[3].end_col, 35);
    }

    #[test]
    fn update_matches_with_options_and_recompute_confirmed_track_whole_word() {
        let buffer = Buffer::from_text("id next_id id", None);
        let mut search = SearchState::default();
        search.update_matches_with_options(&buffer, "id", true);
        assert!(search.whole_word);
        assert_eq!(search.matches.len(), 2);

        search.highlighted = true;
        search.query = "id".to_string();
        search.recompute_confirmed(&buffer);
        assert_eq!(search.matches.len(), 2);

        search.update_matches(&buffer, "id");
        assert!(!search.whole_word);
        assert_eq!(search.matches.len(), 3);
    }
}

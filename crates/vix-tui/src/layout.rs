use ratatui::layout::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneLayout {
    pub pane: Rect,
    pub gutter: Rect,
    pub text: Rect,
    pub status: Rect,
    pub command: Rect,
    pub gutter_digits: usize,
}

pub fn compute_layout(area: Rect, line_count: usize) -> PaneLayout {
    let mut command = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    let mut status = Rect::new(area.x, area.bottom().saturating_sub(2), area.width, 1);

    if area.height == 0 {
        command.height = 0;
        status.height = 0;
        status.y = area.y;
        command.y = area.y;
    } else if area.height == 1 {
        status.height = 0;
        status.y = area.y;
    }

    let pane_height = area.height.saturating_sub(2);
    let pane = Rect::new(area.x, area.y, area.width, pane_height);

    let inner_width = pane.width.saturating_sub(2);
    let inner_height = pane.height.saturating_sub(2);
    let inner_x = pane.x.saturating_add(1);
    let inner_y = pane.y.saturating_add(1);

    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_width = (gutter_digits as u16 + 4).min(inner_width);

    let gutter = Rect::new(inner_x, inner_y, gutter_width, inner_height);

    let text_x = inner_x + gutter_width;
    let text_width = inner_width.saturating_sub(gutter_width);
    let text = Rect::new(text_x, inner_y, text_width, inner_height);

    PaneLayout {
        pane,
        gutter,
        text,
        status,
        command,
        gutter_digits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_layout_subtracts_border_gutter_and_bars() {
        let l = compute_layout(Rect::new(0, 0, 80, 24), 50);
        assert_eq!(l.pane, Rect::new(0, 0, 80, 22));
        assert_eq!(l.status, Rect::new(0, 22, 80, 1));
        assert_eq!(l.command, Rect::new(0, 23, 80, 1));
        assert_eq!(l.gutter_digits, 2);
        // inner width = 78; gutter = " NN │ " (digits + 4 = 6 cols), text = 72 cols, height = 20
        assert_eq!(l.gutter.width, 6);
        assert_eq!(l.text.width, 72);
        assert_eq!(l.text.height, 20);
    }

    #[test]
    fn compute_layout_grows_gutter_for_large_files_and_handles_tiny_terminals() {
        assert_eq!(
            compute_layout(Rect::new(0, 0, 80, 24), 1000).gutter_digits,
            4
        );
        let tiny = compute_layout(Rect::new(0, 0, 4, 2), 10);
        assert!(tiny.text.width <= 4 && tiny.text.height <= 2); // never panics or underflows
    }
}

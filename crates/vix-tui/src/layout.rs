use ratatui::layout::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceAreas {
    pub tabline: Option<Rect>,
    pub explorer: Option<Rect>,
    pub workspace: Rect,
    pub status: Rect,
    pub command: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneInnerLayout {
    pub pane: Rect,
    pub gutter: Rect,
    pub text: Rect,
    pub gutter_digits: usize,
}

pub fn compute_workspace_areas_full(
    area: Rect,
    explorer_visible: bool,
    tabline_visible: bool,
) -> WorkspaceAreas {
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

    let (tabline, content_y, workspace_height) = if tabline_visible && area.height >= 4 {
        (
            Some(Rect::new(area.x, area.y, area.width, 1)),
            area.y + 1,
            area.height.saturating_sub(3),
        )
    } else {
        (None, area.y, area.height.saturating_sub(2))
    };

    let (explorer, workspace) = if explorer_visible && area.width >= 20 {
        let explorer_width = 30.min(area.width / 2);
        (
            Some(Rect::new(
                area.x,
                content_y,
                explorer_width,
                workspace_height,
            )),
            Rect::new(
                area.x + explorer_width,
                content_y,
                area.width.saturating_sub(explorer_width),
                workspace_height,
            ),
        )
    } else {
        (
            None,
            Rect::new(area.x, content_y, area.width, workspace_height),
        )
    };

    WorkspaceAreas {
        tabline,
        explorer,
        workspace,
        status,
        command,
    }
}

pub fn compute_workspace_areas_with_explorer(area: Rect, explorer_visible: bool) -> WorkspaceAreas {
    compute_workspace_areas_full(area, explorer_visible, false)
}

pub fn compute_workspace_areas(area: Rect) -> WorkspaceAreas {
    compute_workspace_areas_full(area, false, false)
}

pub fn compute_pane_layout(pane_rect: Rect, line_count: usize) -> PaneInnerLayout {
    let inner_width = pane_rect.width.saturating_sub(2);
    let inner_height = pane_rect.height.saturating_sub(2);
    let inner_x = pane_rect.x.saturating_add(1);
    let inner_y = pane_rect.y.saturating_add(1);

    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_width = (gutter_digits as u16 + 4).min(inner_width);

    let gutter = Rect::new(inner_x, inner_y, gutter_width, inner_height);

    let text_x = inner_x + gutter_width;
    let text_width = inner_width.saturating_sub(gutter_width);
    let text = Rect::new(text_x, inner_y, text_width, inner_height);

    PaneInnerLayout {
        pane: pane_rect,
        gutter,
        text,
        gutter_digits,
    }
}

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

    #[test]
    fn compute_workspace_areas_and_pane_layout_calculates_correctly() {
        let wa = compute_workspace_areas(Rect::new(0, 0, 80, 24));
        assert_eq!(wa.explorer, None);
        assert_eq!(wa.workspace, Rect::new(0, 0, 80, 22));
        assert_eq!(wa.status, Rect::new(0, 22, 80, 1));
        assert_eq!(wa.command, Rect::new(0, 23, 80, 1));

        let pane = Rect::new(0, 0, 40, 22);
        let pl = compute_pane_layout(pane, 50);
        assert_eq!(pl.pane, Rect::new(0, 0, 40, 22));
        assert_eq!(pl.gutter, Rect::new(1, 1, 6, 20));
        assert_eq!(pl.text, Rect::new(7, 1, 32, 20));
        assert_eq!(pl.gutter_digits, 2);
    }

    #[test]
    fn compute_workspace_areas_with_explorer_tests() {
        // Normal
        let w = compute_workspace_areas_with_explorer(Rect::new(0, 0, 100, 24), true);
        assert_eq!(w.explorer, Some(Rect::new(0, 0, 30, 22)));
        assert_eq!(w.workspace, Rect::new(30, 0, 70, 22));

        // Narrow
        let w = compute_workspace_areas_with_explorer(Rect::new(0, 0, 40, 24), true);
        assert_eq!(w.explorer, Some(Rect::new(0, 0, 20, 22)));
        assert_eq!(w.workspace, Rect::new(20, 0, 20, 22));

        // Tiny
        let w = compute_workspace_areas_with_explorer(Rect::new(0, 0, 16, 24), true);
        assert_eq!(w.explorer, None);
        assert_eq!(w.workspace, Rect::new(0, 0, 16, 22));
    }

    #[test]
    fn compute_workspace_areas_full_with_and_without_tabline() {
        // Tabline off, no sidebar -> identical to compute_workspace_areas
        let off = compute_workspace_areas_full(Rect::new(0, 0, 80, 24), false, false);
        assert_eq!(off.tabline, None);
        assert_eq!(off.explorer, None);
        assert_eq!(off.workspace, Rect::new(0, 0, 80, 22));
        assert_eq!(off.status, Rect::new(0, 22, 80, 1));
        assert_eq!(off.command, Rect::new(0, 23, 80, 1));

        // Tabline on, no sidebar
        let on = compute_workspace_areas_full(Rect::new(0, 0, 80, 24), false, true);
        assert_eq!(on.tabline, Some(Rect::new(0, 0, 80, 1)));
        assert_eq!(on.explorer, None);
        assert_eq!(on.workspace, Rect::new(0, 1, 80, 21));
        assert_eq!(on.status, Rect::new(0, 22, 80, 1));
        assert_eq!(on.command, Rect::new(0, 23, 80, 1));

        // Tabline on + sidebar
        let with_sidebar = compute_workspace_areas_full(Rect::new(0, 0, 100, 24), true, true);
        assert_eq!(with_sidebar.tabline, Some(Rect::new(0, 0, 100, 1)));
        assert_eq!(with_sidebar.explorer, Some(Rect::new(0, 1, 30, 21)));
        assert_eq!(with_sidebar.workspace, Rect::new(30, 1, 70, 21));
        assert_eq!(with_sidebar.status, Rect::new(0, 22, 100, 1));
        assert_eq!(with_sidebar.command, Rect::new(0, 23, 100, 1));

        // Minimum height for tabline == 4
        let min_h = compute_workspace_areas_full(Rect::new(0, 0, 80, 4), false, true);
        assert_eq!(min_h.tabline, Some(Rect::new(0, 0, 80, 1)));
        assert_eq!(min_h.workspace, Rect::new(0, 1, 80, 1));
        assert_eq!(min_h.status, Rect::new(0, 2, 80, 1));
        assert_eq!(min_h.command, Rect::new(0, 3, 80, 1));

        // Tiny height (< 4) disables tabline and falls back cleanly
        let tiny_3 = compute_workspace_areas_full(Rect::new(0, 0, 80, 3), false, true);
        assert_eq!(tiny_3.tabline, None);
        assert_eq!(tiny_3.workspace, Rect::new(0, 0, 80, 1));
        assert_eq!(tiny_3.status, Rect::new(0, 1, 80, 1));
        assert_eq!(tiny_3.command, Rect::new(0, 2, 80, 1));

        let tiny_0 = compute_workspace_areas_full(Rect::new(0, 0, 80, 0), true, true);
        assert_eq!(tiny_0.tabline, None);
        assert_eq!(tiny_0.workspace.height, 0);
    }
}

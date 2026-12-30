use ratatui::layout::Rect;
use vix_core::{
    LayoutRect, compute_layout_rect, compute_pane_layout_rect,
    compute_pane_layout_with_header_rect, compute_sidebar_layout_rect,
    compute_workspace_areas_full_rect, compute_workspace_areas_rect,
    compute_workspace_areas_with_explorer_rect, sidebar_tab_at_col_rect,
};
pub use vix_core::{SIDEBAR_TAB_LEADING, SIDEBAR_TAB_SEP, SIDEBAR_TABS, should_show_pane_header};

pub(crate) const fn to_layout_rect(r: Rect) -> LayoutRect {
    LayoutRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

pub(crate) const fn from_layout_rect(r: LayoutRect) -> Rect {
    Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceAreas {
    pub tabline: Option<Rect>,
    pub explorer: Option<Rect>,
    pub workspace: Rect,
    pub status: Rect,
    pub command: Rect,
}

impl From<vix_core::WorkspaceAreasRect> for WorkspaceAreas {
    fn from(w: vix_core::WorkspaceAreasRect) -> Self {
        Self {
            tabline: w.tabline.map(from_layout_rect),
            explorer: w.explorer.map(from_layout_rect),
            workspace: from_layout_rect(w.workspace),
            status: from_layout_rect(w.status),
            command: from_layout_rect(w.command),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarLayout {
    pub full: Rect,
    pub tabs_row: Option<Rect>,
    pub filter_row: Option<Rect>,
    pub body: Rect,
    pub footer_row: Option<Rect>,
    pub divider: Option<Rect>,
}

impl From<vix_core::SidebarLayoutRect> for SidebarLayout {
    fn from(s: vix_core::SidebarLayoutRect) -> Self {
        Self {
            full: from_layout_rect(s.full),
            tabs_row: s.tabs_row.map(from_layout_rect),
            filter_row: s.filter_row.map(from_layout_rect),
            body: from_layout_rect(s.body),
            footer_row: s.footer_row.map(from_layout_rect),
            divider: s.divider.map(from_layout_rect),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneInnerLayout {
    pub pane: Rect,
    pub header: Option<Rect>,
    pub content: Rect,
    pub gutter: Rect,
    pub text: Rect,
    pub gutter_digits: usize,
}

impl From<vix_core::PaneInnerLayoutRect> for PaneInnerLayout {
    fn from(p: vix_core::PaneInnerLayoutRect) -> Self {
        Self {
            pane: from_layout_rect(p.pane),
            header: p.header.map(from_layout_rect),
            content: from_layout_rect(p.content),
            gutter: from_layout_rect(p.gutter),
            text: from_layout_rect(p.text),
            gutter_digits: p.gutter_digits,
        }
    }
}

pub fn compute_workspace_areas_full(
    area: Rect,
    explorer_visible: bool,
    tabline_visible: bool,
) -> WorkspaceAreas {
    compute_workspace_areas_full_rect(to_layout_rect(area), explorer_visible, tabline_visible)
        .into()
}

pub fn compute_workspace_areas_with_explorer(area: Rect, explorer_visible: bool) -> WorkspaceAreas {
    compute_workspace_areas_with_explorer_rect(to_layout_rect(area), explorer_visible).into()
}

pub fn compute_workspace_areas(area: Rect) -> WorkspaceAreas {
    compute_workspace_areas_rect(to_layout_rect(area)).into()
}

pub fn compute_sidebar_layout(exp_rect: Rect, transparent_bg: bool) -> SidebarLayout {
    compute_sidebar_layout_rect(to_layout_rect(exp_rect), transparent_bg).into()
}

pub fn sidebar_tab_at_col(tabs_row: Rect, col: u16) -> Option<vix_core::SidebarKind> {
    sidebar_tab_at_col_rect(to_layout_rect(tabs_row), col)
}

pub fn compute_pane_layout_with_header(
    pane_rect: Rect,
    line_count: usize,
    show_header: bool,
) -> PaneInnerLayout {
    compute_pane_layout_with_header_rect(to_layout_rect(pane_rect), line_count, show_header).into()
}

pub fn compute_pane_layout(pane_rect: Rect, line_count: usize) -> PaneInnerLayout {
    compute_pane_layout_rect(to_layout_rect(pane_rect), line_count).into()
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
    let l = compute_layout_rect(to_layout_rect(area), line_count);
    PaneLayout {
        pane: from_layout_rect(l.pane),
        gutter: from_layout_rect(l.gutter),
        text: from_layout_rect(l.text),
        status: from_layout_rect(l.status),
        command: from_layout_rect(l.command),
        gutter_digits: l.gutter_digits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_layout_subtracts_border_gutter_and_bars() {
        let l = compute_layout(Rect::new(0, 0, 80, 24), 50);
        assert_eq!(l.pane, Rect::new(0, 1, 80, 21));
        assert_eq!(l.status, Rect::new(0, 22, 80, 1));
        assert_eq!(l.command, Rect::new(0, 23, 80, 1));
        assert_eq!(l.gutter_digits, 2);
        // Borderless single pane (width 80, height 21); pipe-free gutter = " NN  " (digits + 3 = 5 cols), text = 75 cols
        assert_eq!(l.gutter, Rect::new(0, 1, 5, 21));
        assert_eq!(l.text, Rect::new(5, 1, 75, 21));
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
        assert_eq!(pl.header, None);
        assert_eq!(pl.content, Rect::new(0, 0, 40, 22));
        assert_eq!(pl.gutter, Rect::new(0, 0, 5, 22));
        assert_eq!(pl.text, Rect::new(5, 0, 35, 22));
        assert_eq!(pl.gutter_digits, 2);
    }

    #[test]
    fn compute_workspace_areas_with_explorer_tests() {
        // Normal (28-col sidebar per Spec §5.2.A)
        let w = compute_workspace_areas_with_explorer(Rect::new(0, 0, 100, 24), true);
        assert_eq!(w.explorer, Some(Rect::new(0, 0, 28, 22)));
        assert_eq!(w.workspace, Rect::new(28, 0, 72, 22));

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

        // Tabline on + 28-col sidebar
        let with_sidebar = compute_workspace_areas_full(Rect::new(0, 0, 100, 24), true, true);
        assert_eq!(with_sidebar.tabline, Some(Rect::new(0, 0, 100, 1)));
        assert_eq!(with_sidebar.explorer, Some(Rect::new(0, 1, 28, 21)));
        assert_eq!(with_sidebar.workspace, Rect::new(28, 1, 72, 21));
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

    #[test]
    fn compute_pane_layout_borderless_single_vs_split_header_and_tiny() {
        let single = compute_pane_layout_with_header(Rect::new(0, 1, 80, 21), 50, false);
        assert_eq!(single, compute_pane_layout(Rect::new(0, 1, 80, 21), 50));
        assert_eq!(single.pane, Rect::new(0, 1, 80, 21));
        assert_eq!(single.header, None);
        assert_eq!(single.content, Rect::new(0, 1, 80, 21));
        assert_eq!(single.gutter_digits, 2);
        assert_eq!(single.gutter, Rect::new(0, 1, 5, 21));
        assert_eq!(single.text, Rect::new(5, 1, 75, 21));

        let split = compute_pane_layout_with_header(Rect::new(0, 1, 40, 21), 50, true);
        assert_eq!(split.pane, Rect::new(0, 1, 40, 21));
        assert_eq!(split.header, Some(Rect::new(0, 1, 40, 1)));
        assert_eq!(split.content, Rect::new(0, 2, 40, 20));
        assert_eq!(split.gutter_digits, 2);
        assert_eq!(split.gutter, Rect::new(0, 2, 5, 20));
        assert_eq!(split.text, Rect::new(5, 2, 35, 20));

        for tiny_rect in [
            Rect::new(0, 0, 1, 1),
            Rect::new(0, 0, 0, 0),
            Rect::new(0, 0, 4, 1),
            Rect::new(0, 0, 0, 5),
        ] {
            let t = compute_pane_layout_with_header(tiny_rect, 50, true);
            if tiny_rect.height < 2 || tiny_rect.width == 0 {
                assert_eq!(t.header, None);
                assert_eq!(t.content, tiny_rect);
            }
            assert_eq!(t.gutter.width + t.text.width, t.content.width);
            assert_eq!(t.gutter.height, t.content.height);
            assert_eq!(t.text.height, t.content.height);
        }
    }

    #[test]
    fn compute_sidebar_layout_opaque_vs_transparent_and_tiny() {
        let exp = Rect::new(0, 1, 28, 21);
        let opaque = compute_sidebar_layout(exp, false);
        assert_eq!(opaque.full, exp);
        assert_eq!(opaque.divider, None);
        assert_eq!(opaque.tabs_row, Some(Rect::new(0, 1, 28, 1)));
        assert_eq!(opaque.body, Rect::new(0, 3, 28, 17));
        assert_eq!(opaque.footer_row, Some(Rect::new(0, 21, 28, 1)));

        let transparent = compute_sidebar_layout(exp, true);
        assert_eq!(transparent.full, exp);
        assert_eq!(transparent.divider, Some(Rect::new(27, 1, 1, 21)));
        assert_eq!(transparent.tabs_row, Some(Rect::new(0, 1, 27, 1)));
        assert_eq!(transparent.body.width, 27);
        assert_eq!(transparent.body, Rect::new(0, 3, 27, 17));
        assert_eq!(transparent.footer_row, Some(Rect::new(0, 21, 27, 1)));

        for transparent_bg in [false, true] {
            let h0 = compute_sidebar_layout(Rect::new(0, 0, 28, 0), transparent_bg);
            assert_eq!(h0.tabs_row, None);
            assert_eq!(h0.footer_row, None);
            assert_eq!(h0.body.height, 0);

            for h in [1u16, 2, 3, 4] {
                let sl = compute_sidebar_layout(Rect::new(0, 0, 28, h), transparent_bg);
                assert!(sl.body.height >= 1, "height {h} must not starve body");
                if h <= 3 {
                    assert_eq!(sl.footer_row, None);
                } else {
                    assert!(sl.footer_row.is_some());
                }
            }

            let w1 = compute_sidebar_layout(Rect::new(0, 0, 1, 5), transparent_bg);
            assert_eq!(w1.divider, None);
            assert_eq!(w1.body.width, 1);

            let w0 = compute_sidebar_layout(Rect::new(0, 0, 0, 5), transparent_bg);
            assert_eq!(w0.divider, None);
            assert_eq!(w0.body.width, 0);

            for h in [2u16, 3, 4, 10] {
                let hi_y = compute_sidebar_layout(Rect::new(0, u16::MAX, 28, h), transparent_bg);
                assert_eq!(hi_y.body.y, u16::MAX);
            }
        }

        let tr = Rect::new(0, 1, 28, 1);
        assert_eq!(
            sidebar_tab_at_col(tr, 0),
            Some(vix_core::SidebarKind::Workspaces)
        );
        assert_eq!(
            sidebar_tab_at_col(tr, 4),
            Some(vix_core::SidebarKind::Workspaces)
        );
        assert_eq!(
            sidebar_tab_at_col(tr, 5),
            Some(vix_core::SidebarKind::Files)
        );
        assert_eq!(
            sidebar_tab_at_col(tr, 11),
            Some(vix_core::SidebarKind::Files)
        );
        assert_eq!(sidebar_tab_at_col(tr, 12), Some(vix_core::SidebarKind::Git));
        assert_eq!(sidebar_tab_at_col(tr, 16), Some(vix_core::SidebarKind::Git));
        assert_eq!(
            sidebar_tab_at_col(tr, 17),
            Some(vix_core::SidebarKind::Agents)
        );
        assert_eq!(
            sidebar_tab_at_col(tr, 27),
            Some(vix_core::SidebarKind::Agents)
        );
        assert_eq!(sidebar_tab_at_col(tr, 28), None);
    }

    #[test]
    fn sidebar_tab_at_col_maps_all_four_tabs_and_matches_rendered_tab_header() {
        let mut header = String::from(SIDEBAR_TAB_LEADING);
        let mut ranges = Vec::new();
        for (idx, &(kind, label)) in SIDEBAR_TABS.iter().enumerate() {
            if idx > 0 {
                header.push_str(SIDEBAR_TAB_SEP);
            }
            let start = header.len() as u16;
            header.push_str(label);
            let end = (header.len() - 1) as u16;
            ranges.push((kind, label, start, end));
        }

        let tr = Rect::new(4, 1, 28, 1);
        for (kind, label, start, end) in ranges {
            assert_eq!(
                sidebar_tab_at_col(tr, tr.x + start),
                Some(kind),
                "first char of '{label}' at offset {start}"
            );
            assert_eq!(
                sidebar_tab_at_col(tr, tr.x + end),
                Some(kind),
                "last char of '{label}' at offset {end}"
            );
        }
        assert_eq!(sidebar_tab_at_col(tr, 3), None);
        assert_eq!(sidebar_tab_at_col(tr, 32), None);
    }

    #[test]
    fn should_show_pane_header_tracks_multi_pane_and_zoom_state() {
        let mut state =
            vix_core::AppState::new(vix_core::Buffer::empty(), &vix_core::Config::default());
        assert!(!should_show_pane_header(&state, 1));
        assert!(should_show_pane_header(&state, 2));

        state.dispatch(vix_core::Command::SplitPane {
            axis: vix_core::SplitAxis::Vertical,
            path: None,
        });
        assert!(!state.is_active_pane_zoomed());
        assert!(should_show_pane_header(&state, 2));

        state.dispatch(vix_core::Command::ToggleZoomPane);
        assert!(state.is_active_pane_zoomed());
        assert!(should_show_pane_header(&state, 1));
    }
}

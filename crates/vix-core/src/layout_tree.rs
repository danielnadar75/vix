use crate::command::Direction;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DocId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PaneId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TabId(pub usize);

pub const MAX_SPLIT_DEPTH: usize = 32;

/// Horizontal = top/bottom `:sp`, Vertical = left/right `:vsp`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitDragHandle {
    pub path: Vec<bool>,
    pub axis: SplitAxis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct LayoutRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl LayoutRect {
    pub fn right(&self) -> u16 {
        self.x.saturating_add(self.width)
    }
    pub fn bottom(&self) -> u16 {
        self.y.saturating_add(self.height)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SplitNode {
    Leaf(PaneId),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    pub fn pane_depth(&self, target: PaneId) -> Option<usize> {
        match self {
            SplitNode::Leaf(pane_id) => (*pane_id == target).then_some(0),
            SplitNode::Split { first, second, .. } => first
                .pane_depth(target)
                .or_else(|| second.pane_depth(target))
                .map(|d| d + 1),
        }
    }

    pub fn split(&mut self, target: PaneId, axis: SplitAxis, new_pane: PaneId) -> bool {
        self.split_with_ratio(target, axis, new_pane, 0.5)
    }

    pub fn split_with_ratio(
        &mut self,
        target: PaneId,
        axis: SplitAxis,
        new_pane: PaneId,
        ratio: f32,
    ) -> bool {
        self.split_with_ratio_at_depth(target, axis, new_pane, ratio, 0)
    }

    fn split_with_ratio_at_depth(
        &mut self,
        target: PaneId,
        axis: SplitAxis,
        new_pane: PaneId,
        ratio: f32,
        depth: usize,
    ) -> bool {
        match self {
            SplitNode::Leaf(pane_id) => {
                if *pane_id == target {
                    if depth >= MAX_SPLIT_DEPTH {
                        return false;
                    }
                    let old_pane = *pane_id;
                    *self = SplitNode::Split {
                        axis,
                        ratio: ratio.clamp(0.1, 0.9),
                        first: Box::new(SplitNode::Leaf(old_pane)),
                        second: Box::new(SplitNode::Leaf(new_pane)),
                    };
                    true
                } else {
                    false
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.split_with_ratio_at_depth(target, axis, new_pane, ratio, depth + 1)
                    || second.split_with_ratio_at_depth(target, axis, new_pane, ratio, depth + 1)
            }
        }
    }

    pub fn close(&mut self, target: PaneId) -> Option<PaneId> {
        match self {
            SplitNode::Leaf(_) => None,
            SplitNode::Split { first, second, .. } => {
                if first.contains(target) {
                    if matches!(**first, SplitNode::Leaf(p) if p == target) {
                        let survivor = second.first_leaf();
                        *self = *second.clone();
                        return Some(survivor);
                    }
                    first.close(target)
                } else if second.contains(target) {
                    if matches!(**second, SplitNode::Leaf(p) if p == target) {
                        let survivor = first.first_leaf();
                        *self = *first.clone();
                        return Some(survivor);
                    }
                    second.close(target)
                } else {
                    None
                }
            }
        }
    }

    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            SplitNode::Leaf(p) => *p == target,
            SplitNode::Split { first, second, .. } => {
                first.contains(target) || second.contains(target)
            }
        }
    }

    pub fn only(&mut self, keep: PaneId) {
        if self.contains(keep) {
            *self = SplitNode::Leaf(keep);
        }
    }

    /// Resize the innermost enclosing split matching `axis` that contains `target`.
    /// Positive `delta` grows `target`'s side; negative `delta` shrinks it.
    pub fn resize_pane(&mut self, target: PaneId, axis: SplitAxis, delta: f32) -> bool {
        match self {
            SplitNode::Leaf(_) => false,
            SplitNode::Split {
                axis: self_axis,
                ratio,
                first,
                second,
            } => {
                if first.contains(target) {
                    if first.resize_pane(target, axis, delta) {
                        return true;
                    }
                    if *self_axis == axis {
                        *ratio = (*ratio + delta).clamp(0.1, 0.9);
                        return true;
                    }
                    false
                } else if second.contains(target) {
                    if second.resize_pane(target, axis, delta) {
                        return true;
                    }
                    if *self_axis == axis {
                        *ratio = (*ratio - delta).clamp(0.1, 0.9);
                        return true;
                    }
                    false
                } else {
                    false
                }
            }
        }
    }

    fn axis_span(&self, axis: SplitAxis) -> usize {
        match self {
            SplitNode::Leaf(_) => 1,
            SplitNode::Split {
                axis: self_axis,
                first,
                second,
                ..
            } if *self_axis == axis => first.axis_span(axis) + second.axis_span(axis),
            SplitNode::Split { .. } => 1,
        }
    }

    /// Recursively balance split ratios proportionally to each subtree's leaf span along that axis.
    pub fn equalize(&mut self) {
        if let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        {
            let first_span = first.axis_span(*axis);
            let second_span = second.axis_span(*axis);
            *ratio = (first_span as f32 / (first_span + second_span) as f32).clamp(0.1, 0.9);
            first.equalize();
            second.equalize();
        }
    }

    /// Adjust the ratio of the divider at pre-order `divider_index` (matching `compute_dividers(area)`).
    pub fn set_divider_at(
        &mut self,
        area: LayoutRect,
        divider_index: usize,
        col: u16,
        row: u16,
    ) -> bool {
        let mut current = 0usize;
        self.set_divider_at_inner(area, divider_index, col, row, &mut current)
    }

    fn set_divider_at_inner(
        &mut self,
        area: LayoutRect,
        divider_index: usize,
        col: u16,
        row: u16,
        current: &mut usize,
    ) -> bool {
        let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return false;
        };
        let (first_area, divider, second_area) = Self::split_geometry(*axis, *ratio, area);
        if divider.is_some() {
            if *current == divider_index {
                match *axis {
                    SplitAxis::Vertical if area.width >= 3 => {
                        let avail = (area.width - 1) as f32;
                        let rel = col.saturating_sub(area.x) as f32;
                        *ratio = (rel / avail).clamp(0.1, 0.9);
                        return true;
                    }
                    SplitAxis::Horizontal if area.height >= 3 => {
                        let avail = (area.height - 1) as f32;
                        let rel = row.saturating_sub(area.y) as f32;
                        *ratio = (rel / avail).clamp(0.1, 0.9);
                        return true;
                    }
                    _ => return false,
                }
            }
            *current += 1;
        }
        first.set_divider_at_inner(first_area, divider_index, col, row, current)
            || second.set_divider_at_inner(second_area, divider_index, col, row, current)
    }

    pub fn hit_test_vertical_divider(
        &self,
        area: LayoutRect,
        col: u16,
        row: u16,
    ) -> Option<SplitDragHandle> {
        let mut path = Vec::new();
        self.hit_test_vertical_divider_inner(area, col, row, &mut path)
    }

    fn hit_test_vertical_divider_inner(
        &self,
        area: LayoutRect,
        col: u16,
        row: u16,
        path: &mut Vec<bool>,
    ) -> Option<SplitDragHandle> {
        if area.width == 0
            || area.height == 0
            || col < area.x
            || col >= area.right()
            || row < area.y
            || row >= area.bottom()
        {
            return None;
        }
        let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return None;
        };
        let (first_area, divider, second_area) = Self::split_geometry(*axis, *ratio, area);
        if let Some((SplitAxis::Vertical, div)) = divider
            && div.width > 0
            && div.height > 0
            && col >= div.x
            && col < div.right()
            && row >= div.y
            && row < div.bottom()
        {
            return Some(SplitDragHandle {
                path: path.clone(),
                axis: SplitAxis::Vertical,
            });
        }
        path.push(false);
        if let Some(hit) = first.hit_test_vertical_divider_inner(first_area, col, row, path) {
            return Some(hit);
        }
        path.pop();
        path.push(true);
        let hit = second.hit_test_vertical_divider_inner(second_area, col, row, path);
        path.pop();
        hit
    }

    pub fn hit_test_horizontal_seam(
        &self,
        area: LayoutRect,
        col: u16,
        row: u16,
    ) -> Option<SplitDragHandle> {
        let mut path = Vec::new();
        self.hit_test_horizontal_seam_inner(area, col, row, &mut path)
    }

    fn hit_test_horizontal_seam_inner(
        &self,
        area: LayoutRect,
        col: u16,
        row: u16,
        path: &mut Vec<bool>,
    ) -> Option<SplitDragHandle> {
        if area.width == 0
            || area.height == 0
            || col < area.x
            || col >= area.right()
            || row < area.y
            || row >= area.bottom()
        {
            return None;
        }
        let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return None;
        };
        let (first_area, _divider, second_area) = Self::split_geometry(*axis, *ratio, area);
        path.push(false);
        if let Some(hit) = first.hit_test_horizontal_seam_inner(first_area, col, row, path) {
            return Some(hit);
        }
        path.pop();
        path.push(true);
        if let Some(hit) = second.hit_test_horizontal_seam_inner(second_area, col, row, path) {
            return Some(hit);
        }
        path.pop();
        if *axis == SplitAxis::Horizontal
            && area.height >= 2
            && second_area.height > 0
            && row == second_area.y
            && col >= second_area.x
            && col < second_area.right()
        {
            return Some(SplitDragHandle {
                path: path.clone(),
                axis: SplitAxis::Horizontal,
            });
        }
        None
    }

    pub fn drag_split(
        &mut self,
        area: LayoutRect,
        handle: &SplitDragHandle,
        col: u16,
        row: u16,
    ) -> bool {
        self.drag_split_inner(area, &handle.path, handle.axis, col, row)
    }

    fn drag_split_inner(
        &mut self,
        area: LayoutRect,
        path: &[bool],
        target_axis: SplitAxis,
        col: u16,
        row: u16,
    ) -> bool {
        let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return false;
        };
        if let Some((&go_second, rest)) = path.split_first() {
            let (first_area, _divider, second_area) = Self::split_geometry(*axis, *ratio, area);
            if go_second {
                second.drag_split_inner(second_area, rest, target_axis, col, row)
            } else {
                first.drag_split_inner(first_area, rest, target_axis, col, row)
            }
        } else {
            if *axis != target_axis {
                return false;
            }
            match *axis {
                SplitAxis::Vertical if area.width >= 3 => {
                    *ratio = (col.saturating_sub(area.x) as f32 / (area.width - 1) as f32)
                        .clamp(0.1, 0.9);
                    true
                }
                SplitAxis::Horizontal if area.height >= 2 => {
                    *ratio =
                        (row.saturating_sub(area.y) as f32 / area.height as f32).clamp(0.1, 0.9);
                    true
                }
                _ => false,
            }
        }
    }

    pub fn pane_ids(&self) -> Vec<PaneId> {
        let mut ids = Vec::new();
        self.collect_pane_ids(&mut ids);
        ids
    }

    fn collect_pane_ids(&self, ids: &mut Vec<PaneId>) {
        match self {
            SplitNode::Leaf(p) => ids.push(*p),
            SplitNode::Split { first, second, .. } => {
                first.collect_pane_ids(ids);
                second.collect_pane_ids(ids);
            }
        }
    }

    pub fn first_leaf(&self) -> PaneId {
        match self {
            SplitNode::Leaf(p) => *p,
            SplitNode::Split { first, .. } => first.first_leaf(),
        }
    }

    pub fn compute_rects(&self, area: LayoutRect) -> Vec<(PaneId, LayoutRect)> {
        let mut rects = Vec::new();
        self.collect_rects(area, &mut rects);
        rects
    }

    pub fn compute_dividers(&self, area: LayoutRect) -> Vec<(SplitAxis, LayoutRect)> {
        let mut dividers = Vec::new();
        self.collect_dividers(area, &mut dividers);
        dividers
    }

    fn split_geometry(
        axis: SplitAxis,
        ratio: f32,
        area: LayoutRect,
    ) -> (LayoutRect, Option<(SplitAxis, LayoutRect)>, LayoutRect) {
        match axis {
            SplitAxis::Vertical => {
                if area.width >= 3 {
                    let avail = area.width - 1;
                    let first_w = ((avail as f32 * ratio).round() as u16).clamp(1, avail - 1);
                    let first_area = LayoutRect {
                        x: area.x,
                        y: area.y,
                        width: first_w,
                        height: area.height,
                    };
                    let divider = LayoutRect {
                        x: area.x.saturating_add(first_w),
                        y: area.y,
                        width: 1,
                        height: area.height,
                    };
                    let second_area = LayoutRect {
                        x: area.x.saturating_add(first_w).saturating_add(1),
                        y: area.y,
                        width: avail - first_w,
                        height: area.height,
                    };
                    (
                        first_area,
                        Some((SplitAxis::Vertical, divider)),
                        second_area,
                    )
                } else {
                    let first_width = ((area.width as f32 * ratio).round() as u16).min(area.width);
                    let second_width = area.width - first_width;
                    let first_area = LayoutRect {
                        x: area.x,
                        y: area.y,
                        width: first_width,
                        height: area.height,
                    };
                    let second_area = LayoutRect {
                        x: area.x.saturating_add(first_width),
                        y: area.y,
                        width: second_width,
                        height: area.height,
                    };
                    (first_area, None, second_area)
                }
            }
            SplitAxis::Horizontal => {
                let first_height = ((area.height as f32 * ratio).round() as u16).min(area.height);
                let second_height = area.height - first_height;
                let first_area = LayoutRect {
                    x: area.x,
                    y: area.y,
                    width: area.width,
                    height: first_height,
                };
                let second_area = LayoutRect {
                    x: area.x,
                    y: area.y.saturating_add(first_height),
                    width: area.width,
                    height: second_height,
                };
                (first_area, None, second_area)
            }
        }
    }

    fn collect_rects(&self, area: LayoutRect, rects: &mut Vec<(PaneId, LayoutRect)>) {
        match self {
            SplitNode::Leaf(p) => rects.push((*p, area)),
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (first_area, _divider, second_area) = Self::split_geometry(*axis, *ratio, area);
                first.collect_rects(first_area, rects);
                second.collect_rects(second_area, rects);
            }
        }
    }

    fn collect_dividers(&self, area: LayoutRect, dividers: &mut Vec<(SplitAxis, LayoutRect)>) {
        if let SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        {
            let (first_area, divider, second_area) = Self::split_geometry(*axis, *ratio, area);
            if let Some(div) = divider {
                dividers.push(div);
            }
            first.collect_dividers(first_area, dividers);
            second.collect_dividers(second_area, dividers);
        }
    }

    pub fn neighbor(&self, area: LayoutRect, from: PaneId, dir: Direction) -> Option<PaneId> {
        let rects = self.compute_rects(area);
        let from_rect = rects.iter().find(|(id, _)| *id == from).map(|(_, r)| *r)?;

        let mut best_candidate = None;
        let mut best_score = (u16::MAX, 0, u32::MAX); // (edge_gap, overlap (inverted for max), center_dist)

        for (id, rect) in rects {
            if id == from {
                continue;
            }

            let (is_dir, edge_gap, overlap, center_dist) = match dir {
                Direction::Left => {
                    let is_dir = rect.right() <= from_rect.x;
                    let gap = from_rect.x.saturating_sub(rect.right());
                    let overlap = rect
                        .bottom()
                        .min(from_rect.bottom())
                        .saturating_sub(rect.y.max(from_rect.y));
                    let center_y1 = rect.y as u32 * 2 + rect.height as u32;
                    let center_y2 = from_rect.y as u32 * 2 + from_rect.height as u32;
                    let dist = center_y1.abs_diff(center_y2);
                    (is_dir, gap, overlap, dist)
                }
                Direction::Right => {
                    let is_dir = rect.x >= from_rect.right();
                    let gap = rect.x.saturating_sub(from_rect.right());
                    let overlap = rect
                        .bottom()
                        .min(from_rect.bottom())
                        .saturating_sub(rect.y.max(from_rect.y));
                    let center_y1 = rect.y as u32 * 2 + rect.height as u32;
                    let center_y2 = from_rect.y as u32 * 2 + from_rect.height as u32;
                    let dist = center_y1.abs_diff(center_y2);
                    (is_dir, gap, overlap, dist)
                }
                Direction::Up => {
                    let is_dir = rect.bottom() <= from_rect.y;
                    let gap = from_rect.y.saturating_sub(rect.bottom());
                    let overlap = rect
                        .right()
                        .min(from_rect.right())
                        .saturating_sub(rect.x.max(from_rect.x));
                    let center_x1 = rect.x as u32 * 2 + rect.width as u32;
                    let center_x2 = from_rect.x as u32 * 2 + from_rect.width as u32;
                    let dist = center_x1.abs_diff(center_x2);
                    (is_dir, gap, overlap, dist)
                }
                Direction::Down => {
                    let is_dir = rect.y >= from_rect.bottom();
                    let gap = rect.y.saturating_sub(from_rect.bottom());
                    let overlap = rect
                        .right()
                        .min(from_rect.right())
                        .saturating_sub(rect.x.max(from_rect.x));
                    let center_x1 = rect.x as u32 * 2 + rect.width as u32;
                    let center_x2 = from_rect.x as u32 * 2 + from_rect.width as u32;
                    let dist = center_x1.abs_diff(center_x2);
                    (is_dir, gap, overlap, dist)
                }
            };

            if is_dir && overlap > 0 {
                let score = (edge_gap, u16::MAX - overlap, center_dist);
                if score < best_score {
                    best_score = score;
                    best_candidate = Some(id);
                }
            }
        }

        // If no overlapping candidate, try without overlap requirement
        if best_candidate.is_none() {
            for (id, rect) in self.compute_rects(area) {
                if id == from {
                    continue;
                }

                let (is_dir, edge_gap, center_dist) = match dir {
                    Direction::Left => {
                        let is_dir = rect.right() <= from_rect.x;
                        let gap = from_rect.x.saturating_sub(rect.right());
                        let center_y1 = rect.y as u32 * 2 + rect.height as u32;
                        let center_y2 = from_rect.y as u32 * 2 + from_rect.height as u32;
                        let dist = center_y1.abs_diff(center_y2);
                        (is_dir, gap, dist)
                    }
                    Direction::Right => {
                        let is_dir = rect.x >= from_rect.right();
                        let gap = rect.x.saturating_sub(from_rect.right());
                        let center_y1 = rect.y as u32 * 2 + rect.height as u32;
                        let center_y2 = from_rect.y as u32 * 2 + from_rect.height as u32;
                        let dist = center_y1.abs_diff(center_y2);
                        (is_dir, gap, dist)
                    }
                    Direction::Up => {
                        let is_dir = rect.bottom() <= from_rect.y;
                        let gap = from_rect.y.saturating_sub(rect.bottom());
                        let center_x1 = rect.x as u32 * 2 + rect.width as u32;
                        let center_x2 = from_rect.x as u32 * 2 + from_rect.width as u32;
                        let dist = center_x1.abs_diff(center_x2);
                        (is_dir, gap, dist)
                    }
                    Direction::Down => {
                        let is_dir = rect.y >= from_rect.bottom();
                        let gap = rect.y.saturating_sub(from_rect.bottom());
                        let center_x1 = rect.x as u32 * 2 + rect.width as u32;
                        let center_x2 = from_rect.x as u32 * 2 + from_rect.width as u32;
                        let dist = center_x1.abs_diff(center_x2);
                        (is_dir, gap, dist)
                    }
                };

                if is_dir {
                    let score = (edge_gap, u16::MAX, center_dist);
                    if score < best_score {
                        best_score = score;
                        best_candidate = Some(id);
                    }
                }
            }
        }

        best_candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_and_close() {
        let mut root = SplitNode::Leaf(PaneId(1));
        assert!(root.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));
        assert_eq!(root.pane_ids(), vec![PaneId(1), PaneId(2)]);

        let survivor = root.close(PaneId(1));
        assert_eq!(survivor, Some(PaneId(2)));
        assert_eq!(root, SplitNode::Leaf(PaneId(2)));
    }

    #[test]
    fn test_compute_rects() {
        let mut root = SplitNode::Leaf(PaneId(1));
        root.split(PaneId(1), SplitAxis::Vertical, PaneId(2));
        let rects = root.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        });
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].1.width, 50);
        assert_eq!(rects[1].1.x, 51);
        assert_eq!(rects[1].1.width, 49);
    }

    #[test]
    fn vertical_split_reserves_one_col_divider_and_clamps_tiny_widths() {
        let mut root = SplitNode::Leaf(PaneId(1));
        assert!(root.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));

        let area = LayoutRect {
            x: 0,
            y: 1,
            width: 81,
            height: 20,
        };
        let rects = root.compute_rects(area);
        assert_eq!(
            rects,
            vec![
                (
                    PaneId(1),
                    LayoutRect {
                        x: 0,
                        y: 1,
                        width: 40,
                        height: 20,
                    }
                ),
                (
                    PaneId(2),
                    LayoutRect {
                        x: 41,
                        y: 1,
                        width: 40,
                        height: 20,
                    }
                ),
            ]
        );
        assert_eq!(
            root.compute_dividers(area),
            vec![(
                SplitAxis::Vertical,
                LayoutRect {
                    x: 40,
                    y: 1,
                    width: 1,
                    height: 20,
                }
            )]
        );

        for tiny_w in [0u16, 1, 2] {
            let tiny_area = LayoutRect {
                x: 3,
                y: 2,
                width: tiny_w,
                height: 10,
            };
            let tiny_rects = root.compute_rects(tiny_area);
            let total_w: u16 = tiny_rects.iter().map(|(_, r)| r.width).sum();
            assert_eq!(total_w, tiny_w);
            assert!(root.compute_dividers(tiny_area).is_empty());
        }

        // Pure horizontal split emits 0 dividers
        let mut horiz = SplitNode::Leaf(PaneId(1));
        assert!(horiz.split(PaneId(1), SplitAxis::Horizontal, PaneId(2)));
        assert!(horiz.compute_dividers(area).is_empty());

        // Nested vertical + horizontal splits: Horizontal emits 0 dividers, Vertical emits 1
        let mut nested = SplitNode::Leaf(PaneId(1));
        assert!(nested.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));
        assert!(nested.split(PaneId(2), SplitAxis::Horizontal, PaneId(3)));
        assert_eq!(
            nested.compute_dividers(area),
            vec![(
                SplitAxis::Vertical,
                LayoutRect {
                    x: 40,
                    y: 1,
                    width: 1,
                    height: 20,
                }
            )]
        );

        // Horizontal outer + Vertical inner emits divider scoped to top half
        let mut outer_h = SplitNode::Leaf(PaneId(1));
        assert!(outer_h.split(PaneId(1), SplitAxis::Horizontal, PaneId(2)));
        assert!(outer_h.split(PaneId(1), SplitAxis::Vertical, PaneId(3)));
        assert_eq!(
            outer_h.compute_dividers(area),
            vec![(
                SplitAxis::Vertical,
                LayoutRect {
                    x: 40,
                    y: 1,
                    width: 1,
                    height: 10,
                }
            )]
        );
    }
}

#[cfg(test)]
mod additional_tests {
    use super::*;

    #[test]
    fn test_compute_rects_odd_and_tiny_areas() {
        let mut root = SplitNode::Leaf(PaneId(1));
        root.split(PaneId(1), SplitAxis::Vertical, PaneId(2));
        root.split(PaneId(1), SplitAxis::Horizontal, PaneId(3));

        let rects = root.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 81,
            height: 25,
        });
        assert_eq!(rects.len(), 3);

        let sum_width_top = rects
            .iter()
            .filter(|(_, r)| r.y == 0)
            .map(|(_, r)| r.width)
            .sum::<u16>();
        let divider_width = root
            .compute_dividers(LayoutRect {
                x: 0,
                y: 0,
                width: 81,
                height: 25,
            })
            .iter()
            .map(|(_, r)| r.width)
            .sum::<u16>();
        assert_eq!(sum_width_top, 80);
        assert_eq!(sum_width_top + divider_width, 81);

        let sum_height_left = rects
            .iter()
            .filter(|(_, r)| r.x == 0)
            .map(|(_, r)| r.height)
            .sum::<u16>();
        assert_eq!(sum_height_left, 25);

        let _ = root.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        });
        let _ = root.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        });
        let _ = root.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        });
    }

    #[test]
    fn test_only_and_pane_ids() {
        let mut root = SplitNode::Leaf(PaneId(1));
        root.split(PaneId(1), SplitAxis::Vertical, PaneId(2));
        root.split(PaneId(2), SplitAxis::Horizontal, PaneId(3));

        let ids = root.pane_ids();
        assert_eq!(ids, vec![PaneId(1), PaneId(2), PaneId(3)]);

        root.only(PaneId(3));
        assert_eq!(root, SplitNode::Leaf(PaneId(3)));
    }

    #[test]
    fn test_neighbor_2x2_and_l_shape() {
        let mut l_shape = SplitNode::Leaf(PaneId(1));
        l_shape.split(PaneId(1), SplitAxis::Vertical, PaneId(2));
        l_shape.split(PaneId(2), SplitAxis::Horizontal, PaneId(3));

        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };

        let r1 = l_shape.neighbor(area, PaneId(1), Direction::Right).unwrap();
        assert!(r1 == PaneId(2) || r1 == PaneId(3));
        assert_eq!(l_shape.neighbor(area, PaneId(1), Direction::Left), None);

        assert_eq!(
            l_shape.neighbor(area, PaneId(2), Direction::Left),
            Some(PaneId(1))
        );
        assert_eq!(
            l_shape.neighbor(area, PaneId(2), Direction::Down),
            Some(PaneId(3))
        );
        assert_eq!(l_shape.neighbor(area, PaneId(2), Direction::Up), None);
        assert_eq!(l_shape.neighbor(area, PaneId(2), Direction::Right), None);

        assert_eq!(
            l_shape.neighbor(area, PaneId(3), Direction::Left),
            Some(PaneId(1))
        );
        assert_eq!(
            l_shape.neighbor(area, PaneId(3), Direction::Up),
            Some(PaneId(2))
        );
        assert_eq!(l_shape.neighbor(area, PaneId(3), Direction::Down), None);
        assert_eq!(l_shape.neighbor(area, PaneId(3), Direction::Right), None);

        let mut grid2x2 = SplitNode::Leaf(PaneId(1));
        grid2x2.split(PaneId(1), SplitAxis::Horizontal, PaneId(3));
        grid2x2.split(PaneId(1), SplitAxis::Vertical, PaneId(2));
        grid2x2.split(PaneId(3), SplitAxis::Vertical, PaneId(4));

        assert_eq!(
            grid2x2.neighbor(area, PaneId(1), Direction::Right),
            Some(PaneId(2))
        );
        assert_eq!(
            grid2x2.neighbor(area, PaneId(1), Direction::Down),
            Some(PaneId(3))
        );
        assert_eq!(grid2x2.neighbor(area, PaneId(1), Direction::Left), None);
        assert_eq!(grid2x2.neighbor(area, PaneId(1), Direction::Up), None);

        assert_eq!(
            grid2x2.neighbor(area, PaneId(4), Direction::Left),
            Some(PaneId(3))
        );
        assert_eq!(
            grid2x2.neighbor(area, PaneId(4), Direction::Up),
            Some(PaneId(2))
        );
        assert_eq!(grid2x2.neighbor(area, PaneId(4), Direction::Right), None);
        assert_eq!(grid2x2.neighbor(area, PaneId(4), Direction::Down), None);
    }

    #[test]
    fn resize_pane_grows_and_shrinks_both_first_and_second_children_and_clamps() {
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 101,
            height: 20,
        };
        let mut tree = SplitNode::Leaf(PaneId(1));
        assert!(tree.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));

        // Grow first child (left)
        assert!(tree.resize_pane(PaneId(1), SplitAxis::Vertical, 0.1));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.6).abs() < 1e-5, "expected ~0.6, got {ratio}");
        } else {
            panic!("expected Split");
        }
        let rects = tree.compute_rects(area);
        assert_eq!(rects[0].1.width, 60);
        assert_eq!(rects[1].1.width, 40);

        // Grow second child (right) -> ratio decreases by 0.2 (0.6 -> 0.4)
        assert!(tree.resize_pane(PaneId(2), SplitAxis::Vertical, 0.2));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.4).abs() < 1e-5, "expected ~0.4, got {ratio}");
        } else {
            panic!("expected Split");
        }
        let rects = tree.compute_rects(area);
        assert_eq!(rects[0].1.width, 40);
        assert_eq!(rects[1].1.width, 60);

        // Clamp high to 0.9
        assert!(tree.resize_pane(PaneId(1), SplitAxis::Vertical, 0.5));
        assert!(tree.resize_pane(PaneId(1), SplitAxis::Vertical, 0.5));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.9).abs() < 1e-5, "expected 0.9, got {ratio}");
        }

        // Clamp low to 0.1
        assert!(tree.resize_pane(PaneId(1), SplitAxis::Vertical, -0.5));
        assert!(tree.resize_pane(PaneId(1), SplitAxis::Vertical, -0.5));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.1).abs() < 1e-5, "expected 0.1, got {ratio}");
        }

        // No Horizontal ancestor exists
        assert!(!tree.resize_pane(PaneId(2), SplitAxis::Horizontal, 0.1));

        // Nested: Vertical(Leaf(1), Horizontal(Leaf(2), Vertical(Leaf(3), Leaf(4))))
        let mut nested = SplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(SplitNode::Leaf(PaneId(1))),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf(PaneId(2))),
                second: Box::new(SplitNode::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.5,
                    first: Box::new(SplitNode::Leaf(PaneId(3))),
                    second: Box::new(SplitNode::Leaf(PaneId(4))),
                }),
            }),
        };

        // Resizing PaneId(4) vertically adjusts inner Vertical(3, 4): 0.5 -> 0.4, outer stays 0.5
        assert!(nested.resize_pane(PaneId(4), SplitAxis::Vertical, 0.1));
        if let SplitNode::Split { ratio, second, .. } = &nested {
            assert!((*ratio - 0.5).abs() < 1e-5, "outer ratio should stay 0.5");
            if let SplitNode::Split { second: inner, .. } = second.as_ref() {
                if let SplitNode::Split {
                    ratio: inner_ratio, ..
                } = inner.as_ref()
                {
                    assert!(
                        (*inner_ratio - 0.4).abs() < 1e-5,
                        "inner ratio should be 0.4, got {inner_ratio}"
                    );
                } else {
                    panic!("expected inner Vertical split");
                }
            } else {
                panic!("expected Horizontal split");
            }
        }

        // Resizing PaneId(2) vertically walks past Horizontal and adjusts outer Vertical: 0.5 -> 0.4
        assert!(nested.resize_pane(PaneId(2), SplitAxis::Vertical, 0.1));
        if let SplitNode::Split { ratio, .. } = &nested {
            assert!(
                (*ratio - 0.4).abs() < 1e-5,
                "outer ratio should be 0.4, got {ratio}"
            );
        }
    }

    #[test]
    fn equalize_balances_two_way_three_way_and_grid_trees() {
        // 2-way skewed
        let mut two = SplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.85,
            first: Box::new(SplitNode::Leaf(PaneId(1))),
            second: Box::new(SplitNode::Leaf(PaneId(2))),
        };
        two.equalize();
        let rects2 = two.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 21,
            height: 10,
        });
        assert_eq!(rects2[0].1.width, 10);
        assert_eq!(rects2[1].1.width, 10);

        // 3-way skewed
        let mut three = SplitNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.8,
            first: Box::new(SplitNode::Leaf(PaneId(1))),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.8,
                first: Box::new(SplitNode::Leaf(PaneId(2))),
                second: Box::new(SplitNode::Leaf(PaneId(3))),
            }),
        };
        three.equalize();
        let rects3 = three.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 32,
            height: 10,
        });
        assert_eq!(rects3.len(), 3);
        let widths: Vec<u16> = rects3.iter().map(|(_, r)| r.width).collect();
        let min_w = *widths.iter().min().unwrap();
        let max_w = *widths.iter().max().unwrap();
        assert!(
            max_w - min_w <= 1,
            "expected balanced widths within 1 cell, got {widths:?}"
        );
        assert_eq!(widths, vec![10, 10, 10]);

        // 2x2 skewed grid
        let mut grid = SplitNode::Split {
            axis: SplitAxis::Horizontal,
            ratio: 0.8,
            first: Box::new(SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.2,
                first: Box::new(SplitNode::Leaf(PaneId(1))),
                second: Box::new(SplitNode::Leaf(PaneId(2))),
            }),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.8,
                first: Box::new(SplitNode::Leaf(PaneId(3))),
                second: Box::new(SplitNode::Leaf(PaneId(4))),
            }),
        };
        grid.equalize();
        let grid_rects = grid.compute_rects(LayoutRect {
            x: 0,
            y: 0,
            width: 41,
            height: 20,
        });
        for (_, r) in grid_rects {
            assert_eq!(r.width, 20);
            assert_eq!(r.height, 10);
        }
    }

    #[test]
    fn set_divider_at_updates_targeted_split_ratio_and_handles_tiny_areas() {
        let area = LayoutRect {
            x: 0,
            y: 0,
            width: 101,
            height: 20,
        };
        let mut tree = SplitNode::Leaf(PaneId(1));
        assert!(tree.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));

        assert!(tree.set_divider_at(area, 0, 70, 5));
        let rects = tree.compute_rects(area);
        assert_eq!(rects[0].1.width, 70);
        assert_eq!(rects[1].1.width, 30);

        // Out-of-range divider index returns false
        assert!(!tree.set_divider_at(area, 5, 30, 5));

        // Tiny area never panics and returns false
        let tiny = LayoutRect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        };
        assert!(!tree.set_divider_at(tiny, 0, 1, 0));
    }

    #[test]
    fn split_drag_handle_vertical_and_horizontal_hit_and_drag_clamp() {
        let area = LayoutRect {
            x: 0,
            y: 1,
            width: 81,
            height: 20,
        };
        let mut tree = SplitNode::Leaf(PaneId(1));
        assert!(tree.split(PaneId(1), SplitAxis::Vertical, PaneId(2)));
        assert!(tree.split(PaneId(1), SplitAxis::Horizontal, PaneId(4)));
        assert!(tree.split(PaneId(2), SplitAxis::Horizontal, PaneId(3)));
        assert!(tree.split(PaneId(3), SplitAxis::Horizontal, PaneId(5)));

        // Vertical divider at col 40, y in 1..21 -> root path []
        let root_v = tree.hit_test_vertical_divider(area, 40, 8);
        assert_eq!(
            root_v,
            Some(SplitDragHandle {
                path: vec![],
                axis: SplitAxis::Vertical,
            })
        );
        assert_eq!(tree.hit_test_vertical_divider(area, 39, 8), None);
        assert_eq!(tree.hit_test_vertical_divider(area, 41, 8), None);
        assert_eq!(tree.hit_test_vertical_divider(area, 40, 0), None);
        assert_eq!(tree.hit_test_vertical_divider(area, 40, 21), None);

        // Horizontal seams:
        // Left Horizontal (`path: [false]`) splits y=1..21 into 1..11 and 11..21 -> seam at row 11
        let left_h = tree.hit_test_horizontal_seam(area, 10, 11);
        assert_eq!(
            left_h,
            Some(SplitDragHandle {
                path: vec![false],
                axis: SplitAxis::Horizontal,
            })
        );
        // Top of workspace is not a horizontal split seam
        assert_eq!(tree.hit_test_horizontal_seam(area, 10, 1), None);

        // Right outer Horizontal (`path: [true]`) seam at row 11, nested inner Horizontal (`path: [true, true]`) seam at row 16
        let right_outer_h = tree.hit_test_horizontal_seam(area, 60, 11);
        assert_eq!(
            right_outer_h,
            Some(SplitDragHandle {
                path: vec![true],
                axis: SplitAxis::Horizontal,
            })
        );
        let right_inner_h = tree.hit_test_horizontal_seam(area, 60, 16);
        assert_eq!(
            right_inner_h,
            Some(SplitDragHandle {
                path: vec![true, true],
                axis: SplitAxis::Horizontal,
            })
        );

        // Dragging right outer horizontal split to row 6 -> (6 - 1) / 20 = 0.25, leaving root vertical & left horizontal untouched
        assert!(tree.drag_split(area, right_outer_h.as_ref().unwrap(), 60, 6));
        match &tree {
            SplitNode::Split {
                ratio: root_ratio,
                first,
                second,
                ..
            } => {
                assert!((*root_ratio - 0.5).abs() < 1e-6);
                match first.as_ref() {
                    SplitNode::Split { ratio: l_ratio, .. } => {
                        assert!((*l_ratio - 0.5).abs() < 1e-6);
                    }
                    other => panic!("expected left Split, got {other:?}"),
                }
                match second.as_ref() {
                    SplitNode::Split { ratio: r_ratio, .. } => {
                        assert!((*r_ratio - 0.25).abs() < 1e-6, "got {r_ratio}");
                    }
                    other => panic!("expected right Split, got {other:?}"),
                }
            }
            other => panic!("expected root Split, got {other:?}"),
        }

        // Clamping to [0.1, 0.9] for both Vertical and Horizontal
        let root_handle = root_v.unwrap();
        assert!(tree.drag_split(area, &root_handle, 0, 5));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.1).abs() < 1e-6);
        }
        assert!(tree.drag_split(area, &root_handle, 999, 5));
        if let SplitNode::Split { ratio, .. } = &tree {
            assert!((*ratio - 0.9).abs() < 1e-6);
        }

        let left_handle = left_h.unwrap();
        assert!(tree.drag_split(area, &left_handle, 5, 0));
        if let SplitNode::Split { first, .. } = &tree
            && let SplitNode::Split { ratio, .. } = first.as_ref()
        {
            assert!((*ratio - 0.1).abs() < 1e-6);
        }
        assert!(tree.drag_split(area, &left_handle, 5, 999));
        if let SplitNode::Split { first, .. } = &tree
            && let SplitNode::Split { ratio, .. } = first.as_ref()
        {
            assert!((*ratio - 0.9).abs() < 1e-6);
        }

        // Tiny / zero areas never panic and return None / false
        for tiny in [
            LayoutRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            LayoutRect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            },
        ] {
            assert_eq!(tree.hit_test_vertical_divider(tiny, 0, 0), None);
            assert_eq!(tree.hit_test_horizontal_seam(tiny, 0, 0), None);
            assert!(!tree.drag_split(tiny, &root_handle, 1, 0));
            assert!(!tree.drag_split(tiny, &left_handle, 1, 0));
        }
    }
}

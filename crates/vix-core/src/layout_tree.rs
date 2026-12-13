use crate::command::Direction;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DocId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PaneId(pub usize);

/// Horizontal = top/bottom `:sp`, Vertical = left/right `:vsp`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
    pub fn split(&mut self, target: PaneId, axis: SplitAxis, new_pane: PaneId) -> bool {
        match self {
            SplitNode::Leaf(pane_id) => {
                if *pane_id == target {
                    let old_pane = *pane_id;
                    *self = SplitNode::Split {
                        axis,
                        ratio: 0.5,
                        first: Box::new(SplitNode::Leaf(old_pane)),
                        second: Box::new(SplitNode::Leaf(new_pane)),
                    };
                    true
                } else {
                    false
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.split(target, axis, new_pane) || second.split(target, axis, new_pane)
            }
        }
    }

    #[allow(clippy::collapsible_if)]
    pub fn close(&mut self, target: PaneId) -> Option<PaneId> {
        match self {
            SplitNode::Leaf(_) => None,
            SplitNode::Split { first, second, .. } => {
                if first.contains(target) {
                    if let SplitNode::Leaf(p) = **first {
                        if p == target {
                            let survivor = second.first_leaf();
                            *self = *second.clone();
                            return Some(survivor);
                        }
                    }
                    first.close(target)
                } else if second.contains(target) {
                    if let SplitNode::Leaf(p) = **second {
                        if p == target {
                            let survivor = first.first_leaf();
                            *self = *first.clone();
                            return Some(survivor);
                        }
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

    fn collect_rects(&self, area: LayoutRect, rects: &mut Vec<(PaneId, LayoutRect)>) {
        match self {
            SplitNode::Leaf(p) => rects.push((*p, area)),
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => match axis {
                SplitAxis::Vertical => {
                    let first_width = (area.width as f32 * ratio).round() as u16;
                    let first_width = first_width.min(area.width);
                    let second_width = area.width - first_width;
                    let mut first_area = area;
                    first_area.width = first_width;
                    let mut second_area = area;
                    second_area.x += first_width;
                    second_area.width = second_width;
                    first.collect_rects(first_area, rects);
                    second.collect_rects(second_area, rects);
                }
                SplitAxis::Horizontal => {
                    let first_height = (area.height as f32 * ratio).round() as u16;
                    let first_height = first_height.min(area.height);
                    let second_height = area.height - first_height;
                    let mut first_area = area;
                    first_area.height = first_height;
                    let mut second_area = area;
                    second_area.y += first_height;
                    second_area.height = second_height;
                    first.collect_rects(first_area, rects);
                    second.collect_rects(second_area, rects);
                }
            },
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
        assert_eq!(rects[1].1.width, 50);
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
        assert_eq!(sum_width_top, 81);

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
}

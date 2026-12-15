//! Track the fixed controls above the editor without reading message text.
use super::{ax_attr, ax_bounds, ax_children, ax_string, kCFBooleanTrue, CfOwned, Rect};

#[derive(Default)]
pub(super) struct Footer {
    // A stable outer group usually grows when Codex mounts a question.
    outer: Option<CfOwned>,
    // Queued items can instead be positioned above the group's layout box.
    containers: Vec<(CfOwned, CfOwned)>,
    rows: Vec<CfOwned>,
    popups: Vec<CfOwned>,
}

// With the right pane open Codex offsets the entire conversation by 46 pt.
// The conversation and its scrolling background both extend through the
// editor. Neither is a footer, even if its top clears the window buttons.
// A real question can still reach the title bar when it ends above the input.
fn is_footer_region(frame: Rect, card: Rect, region: Rect) -> bool {
    let below_title = region.y >= frame.y + 44.0;
    let covers_body = region.y < frame.y + 96.0 && region.max_y() >= card.max_y() - 3.0;
    below_title && !covers_body
}

fn encloses_editor(frame: Rect, card: Rect, group: Rect) -> bool {
    group.x <= card.x + 3.0
        && group.max_x() >= card.max_x() - 3.0
        && group.y <= card.y + 3.0
        && group.max_y() >= card.max_y() - 3.0
        && group.max_y() <= frame.max_y() + 3.0
        && is_footer_region(frame, card, group)
}

fn spans_editor(card: Rect, row: Rect) -> bool {
    let overlap = row.max_x().min(card.max_x()) - row.x.max(card.x);
    row.height >= 18.0 && overlap >= card.width * 0.55
}

fn include_rows(card: Rect, outer: Option<Rect>, mut rows: Vec<Rect>) -> Rect {
    let mut top = outer.map_or(card.y, |r| r.y.min(card.y));
    // Start next to the input and walk upward. The order in AXChildren is
    // not necessarily the visual order, especially during a queue reorder.
    rows.sort_by(|a, b| b.max_y().total_cmp(&a.max_y()));
    for row in rows {
        if spans_editor(card, row)
            && row.y < top
            && row.max_y() >= top - 24.0
            && row.max_y() <= card.max_y() + 3.0
        {
            top = row.y;
        }
    }
    Rect {
        y: top,
        height: card.max_y() - top,
        ..card
    }
}

impl Footer {
    pub(super) fn is_detached(&self) -> bool {
        self.outer.as_ref().and_then(ax_bounds).is_none()
    }

    pub(super) fn discover(editor: &CfOwned, frame: Rect) -> Self {
        let mut result = Self::default();
        let Some(card) = ax_bounds(editor) else {
            return result;
        };
        // The model list lives outside the footer. Its outer AX frame can
        // keep the smaller first menu's bounds even after the list opens.
        // Cache the triggers on the input card and follow their live state.
        result.popups = ax_children(editor)
            .into_iter()
            .filter(|child| ax_string(child, "AXRole").as_deref() == Some("AXPopUpButton"))
            .collect();
        let mut node = editor.clone();
        for _ in 0..10 {
            let Some(parent) = ax_attr(&node, "AXParent") else {
                break;
            };
            let Some(group) = ax_bounds(&parent) else {
                break;
            };
            if !encloses_editor(frame, card, group) {
                break;
            }
            result.containers.push((parent.clone(), node));
            node = parent;
        }
        if !result.containers.is_empty() {
            result.outer = Some(node);
        }
        result
    }

    pub(super) fn menu_open(&self) -> bool {
        self.popups.iter().any(|button| {
            ax_attr(button, "AXExpanded").is_some_and(|v| v.as_ptr() == unsafe { kCFBooleanTrue })
        })
    }

    // Check for added/removed siblings on normal layout ticks. The fast
    // position poll reuses cached elements for bounds and menu state.
    pub(super) fn refresh_rows(&mut self, card: Rect, frame: Rect) {
        self.rows.clear();
        for (container, editor_branch) in &self.containers {
            for child in ax_children(container).into_iter().rev().take(32) {
                if child == *editor_branch {
                    continue;
                }
                if let Some(r) = ax_bounds(&child) {
                    if spans_editor(card, r) && is_footer_region(frame, card, r) && r.y < card.y {
                        self.rows.push(child);
                    }
                }
            }
        }
    }

    pub(super) fn bounds(&self, card: Rect, frame: Rect) -> Rect {
        if self.outer.is_none() {
            return card;
        }
        let outer = self
            .outer
            .as_ref()
            .and_then(ax_bounds)
            .filter(|r| encloses_editor(frame, card, *r));
        let rows = self
            .rows
            .iter()
            .filter_map(ax_bounds)
            .filter(|r| is_footer_region(frame, card, *r))
            .collect();
        include_rows(card, outer, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Rect = Rect {
        x: -2560.,
        y: 30.,
        width: 2560.,
        height: 1410.,
    };
    const EDITOR: Rect = Rect {
        x: -1495.,
        y: 1326.,
        width: 737.,
        height: 98.,
    };
    const FOOTER: Rect = Rect {
        x: -2253.,
        y: 1326.,
        width: 2253.,
        height: 114.,
    };

    #[test]
    fn split_view_conversation_is_not_a_full_height_question() {
        let frame = Rect { width: 2556., ..FRAME };
        let card = Rect { x: -1657., ..EDITOR };
        let footer = Rect { width: 1929., ..FOOTER };
        let pane = Rect { y: 76., height: 1364., ..footer };
        let history = Rect { x: -1673., width: 769., ..pane };
        let backdrop = Rect { y: 84., height: 1348., ..pane };
        assert!(encloses_editor(frame, card, footer));
        for region in [pane, history, backdrop] {
            assert!(!encloses_editor(frame, card, region));
            assert!(!is_footer_region(frame, card, region));
        }
        // The same AX element can change bounds during a pane transition.
        let rows = [backdrop, history]
            .into_iter()
            .filter(|r| is_footer_region(frame, card, *r))
            .collect();
        assert_eq!(include_rows(card, Some(footer), rows), card);
        let question = Rect { y: 86., height: 1232., ..card };
        assert!(is_footer_region(frame, card, question));
        assert_eq!(include_rows(card, Some(footer), vec![question]).y, 86.);
    }

    #[test]
    fn question_reserves_vertical_space_without_changing_strip_width() {
        let question = Rect {
            y: 1046.,
            height: 394.,
            ..FOOTER
        };
        assert!(encloses_editor(FRAME, EDITOR, question));
        let bounds = include_rows(EDITOR, Some(question), vec![]);
        assert_eq!(
            (bounds.x, bounds.width, bounds.y),
            (EDITOR.x, EDITOR.width, 1046.)
        );
        assert_eq!(bounds.max_y(), EDITOR.max_y());
        assert!(!encloses_editor(FRAME, EDITOR, FRAME));
    }

    #[test]
    fn queued_rows_stack_above_a_question_and_leave_without_stale_padding() {
        let question = Rect {
            y: 1110.,
            height: 208.,
            ..EDITOR
        };
        let first = Rect {
            y: 1052.,
            height: 52.,
            ..EDITOR
        };
        let second = Rect {
            x: -1480.,
            y: 946.,
            width: 707.,
            height: 98.,
        };
        let combined = include_rows(EDITOR, None, vec![first, question, second]);
        assert_eq!(combined.y, 946.);
        assert_eq!(include_rows(EDITOR, None, vec![question]).y, 1110.);
        assert_eq!(include_rows(EDITOR, Some(FOOTER), vec![]), EDITOR);
    }

    #[test]
    fn narrow_queue_ignores_unrelated_controls_and_history() {
        let editor = Rect {
            x: 187.,
            y: 730.,
            width: 288.,
            height: 98.,
        };
        let row = Rect {
            x: 199.,
            y: 642.,
            width: 264.,
            height: 80.,
        };
        let arrow = Rect {
            x: 314.,
            y: 595.,
            width: 33.,
            height: 32.,
        };
        let sidebar = Rect {
            x: 0.,
            y: 570.,
            width: 171.,
            height: 68.,
        };
        let gap = Rect {
            y: 490.,
            height: 104.,
            ..row
        };
        assert_eq!(
            include_rows(editor, None, vec![arrow, sidebar, gap, row]).y,
            642.
        );
    }
}

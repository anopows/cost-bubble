//! Track the fixed controls above the editor without reading message text.
use super::{ax_attr, ax_bounds, ax_children, ax_hit, ax_string, kCFBooleanTrue, CfOwned, Rect};

#[derive(Default)]
pub(super) struct Footer {
    // A stable outer group usually grows when Codex mounts a question.
    outer: Option<CfOwned>,
    // Queued items can instead be positioned above the group's layout box.
    containers: Vec<(CfOwned, CfOwned)>,
    rows: Vec<CfOwned>,
    popups: Vec<CfOwned>,
}

// Codex owns the toolbar. Only use a measured gap between its controls,
// including the small status icon just before the model picker.
fn toolbar_slot(card: Rect, mut controls: Vec<Rect>) -> Option<Rect> {
    let center = card.max_y() - 22.0;
    controls.retain(|r| {
        !r.is_empty() && r.y <= center && r.max_y() >= center
            && r.max_x() > card.x && r.x < card.max_x()
    });
    controls.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut end = controls.first()?.max_x();
    let mut best = None;
    for r in &controls[1..] {
        let left = end.ceil() + 5.0;
        let width = r.x.floor() - 5.0 - left;
        if width >= 60.0 && best.is_none_or(|b: Rect| width > b.width) {
            best = Some(Rect { x: left, y: (center - 13.0).round(), width, height: 26.0 });
        }
        end = end.max(r.max_x());
    }
    best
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

fn footer_row(card: Rect, row: Rect) -> bool {
    let overlap = row.max_x().min(card.max_x()) - row.x.max(card.x);
    // Questions and queues span the editor. A floating changes summary
    // can be much narrower. Exclude the small scroll-to-bottom button
    // and controls mostly outside the chat column.
    let compact = row.width >= 96.0 && row.height >= 24.0 && overlap >= row.width * 0.8;
    row.height >= 18.0 && (overlap >= card.width * 0.55 || compact)
}

fn centered_summary(card: Rect, row: Rect) -> bool {
    let center = card.x + card.width / 2.0;
    (96.0..=360.0).contains(&row.width)
        && row.width <= card.width * 0.85
        && (18.0..=52.0).contains(&row.height)
        && (row.x + row.width / 2.0 - center).abs() <= 12.0
        && row.max_y() <= card.y + 3.0
}

// The centered file summary can float outside the footer hierarchy. Probe
// its lane in Codex itself and walk from an inner label to the whole pill.
fn changes_summary(app: &CfOwned, card: Rect) -> Option<CfOwned> {
    let x = card.x + card.width / 2.0;
    let y = card.y - 22.0;
    let mut node = ax_hit(app, x, y)?;
    let mut summary = None;
    for _ in 0..4 {
        let Some(r) = ax_bounds(&node) else { break };
        if r.height > 52.0 || r.width > 360.0 || !r.contains(x, y) {
            break;
        }
        if centered_summary(card, r) {
            summary = Some(node.clone());
        }
        let Some(parent) = ax_attr(&node, "AXParent") else {
            break;
        };
        node = parent;
    }
    summary
}

fn include_rows(card: Rect, outer: Option<Rect>, mut rows: Vec<Rect>) -> Rect {
    let mut top = outer.map_or(card.y, |r| r.y.min(card.y));
    // Start next to the input and walk upward. The order in AXChildren is
    // not necessarily the visual order, especially during a queue reorder.
    rows.sort_by(|a, b| b.max_y().total_cmp(&a.max_y()));
    for row in rows {
        // Allow a detached popup within the tallest strip's footprint
        // (57 pt at maximum zoom, plus 10 pt clearance on either side).
        // Higher rows must belong to the same stack.
        let gap = if top == card.y { 77.0 } else { 24.0 };
        if (footer_row(card, row) || centered_summary(card, row))
            && row.y < top
            && row.max_y() >= top - gap
            && row.max_y() <= card.max_y() + 3.0
        {
            top = row.y;
        }
    }
    // A shallow AX wrapper may account for only the 32 pt pill or
    // its inner label. Include its inset and border before the controller
    // adds its normal 10 pt gap. Never pad a bare editor or a tall stack.
    if (18.0..44.0).contains(&(card.y - top)) {
        top = card.y - 44.0;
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

    pub(super) fn toolbar(&mut self, editor: &CfOwned, card: Rect) -> Option<Rect> {
        // Buttons can mount independently of the input, e.g. when a turn starts.
        // Retain popup triggers for the fast menu check between layout polls.
        let children = ax_children(editor);
        let bounds = children.iter().filter_map(ax_bounds).collect();
        self.popups = children.into_iter()
            .filter(|child| ax_string(child, "AXRole").as_deref() == Some("AXPopUpButton"))
            .collect();
        toolbar_slot(card, bounds)
    }

    pub(super) fn menu_open(&self) -> bool {
        self.popups.iter().any(|button| {
            ax_attr(button, "AXExpanded").is_some_and(|v| v.as_ptr() == unsafe { kCFBooleanTrue })
        })
    }

    // Check for added/removed siblings on normal layout ticks. The fast
    // position poll reuses cached elements for bounds and menu state.
    pub(super) fn refresh_rows(&mut self, app: &CfOwned, card: Rect, frame: Rect) {
        self.rows.clear();
        let mut consider = |child: CfOwned| {
            if ax_bounds(&child).is_some_and(|r| {
                r.y < card.y && footer_row(card, r) && is_footer_region(frame, card, r)
            }) {
                self.rows.push(child);
            }
        };
        for (container, editor_branch) in &self.containers {
            for child in ax_children(container).into_iter().rev().take(32) {
                if child != *editor_branch {
                    consider(child);
                }
            }
        }
        if let Some(summary) = changes_summary(app, card) {
            if !self.rows.contains(&summary) {
                self.rows.push(summary);
            }
        }
    }

    pub(super) fn bounds(&self, card: Rect, frame: Rect) -> Rect {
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

    #[test]
    fn inline_slot_clears_status_icon_and_both_button_groups() {
        let card = Rect { x: 323., y: 842., width: 552., height: 98. };
        let button = |x, width| Rect { x, y: 904., width, height: 28. };
        let mut controls = vec![button(640., 155.), button(331., 28.), button(359., 112.),
            button(803., 28.), button(839., 28.), Rect { x: 620., y: 910., width: 17., height: 16. },
            Rect { x: 335., y: 856., width: 528., height: 40. }];
        let slot = toolbar_slot(card, controls.clone()).unwrap();
        assert_eq!(slot, Rect { x: 476., y: 905., width: 139., height: 26. });
        controls.push(button(510., 90.));
        assert!(toolbar_slot(card, controls).is_none());
        assert!(toolbar_slot(card, vec![button(640., 155.)]).is_none());
    }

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
    fn centered_changes_pill_has_clearance_even_with_only_the_inner_ax_frame() {
        let pill = Rect {
            x: EDITOR.x + (EDITOR.width - 160.) / 2.,
            y: EDITOR.y - 42.,
            width: 160.,
            height: 32.,
        };
        let label = Rect {
            x: pill.x + 12.,
            y: pill.y + 9.,
            width: 136.,
            height: 18.,
        };
        let wrapper = Rect {
            y: EDITOR.y - 32.,
            height: FOOTER.height + 32.,
            ..FOOTER
        };
        assert!(centered_summary(EDITOR, pill));
        assert!(centered_summary(EDITOR, label));
        assert!(!centered_summary(
            EDITOR,
            Rect {
                width: 32.,
                x: pill.x + 64.,
                ..pill
            }
        ));
        for rows in [vec![], vec![label], vec![pill]] {
            let bounds = include_rows(EDITOR, Some(wrapper), rows);
            assert!(bounds.y - 10. <= pill.y - 12.);
            assert_eq!(bounds.max_y(), EDITOR.max_y());
        }
        assert_eq!(include_rows(EDITOR, None, vec![label]).y, EDITOR.y - 44.);
        assert_eq!(include_rows(EDITOR, None, vec![]), EDITOR);
    }

    #[test]
    fn compact_changes_card_reserves_its_full_height_and_releases_it_on_close() {
        let summary = Rect {
            x: EDITOR.x + 222.,
            y: EDITOR.y - 52.,
            width: 293.,
            height: 40.,
        };
        let list = Rect {
            y: summary.y - 188.,
            height: 228.,
            ..summary
        };
        for popup in [summary, list] {
            let occupied = include_rows(EDITOR, Some(FOOTER), vec![popup]);
            assert_eq!(occupied.y, popup.y);
            assert_eq!((occupied.x, occupied.width), (EDITOR.x, EDITOR.width));
            assert_eq!(occupied.max_y(), EDITOR.max_y());
        }
        assert_eq!(include_rows(EDITOR, Some(FOOTER), vec![]), EDITOR);
    }

    #[test]
    fn floating_changes_clear_the_strip_even_when_detached_from_the_editor() {
        let summary = Rect {
            x: EDITOR.max_x() - 240.,
            y: EDITOR.y - 84.,
            width: 240.,
            height: 40.,
        };
        let pane = Rect {
            x: EDITOR.max_x() - 12.,
            ..summary
        };
        let arrow = Rect {
            width: 32.,
            height: 32.,
            ..summary
        };
        let zoomed = Rect {
            y: EDITOR.y - 105.,
            ..summary
        };
        let far = Rect {
            y: EDITOR.y - 140.,
            ..summary
        };
        assert_eq!(include_rows(EDITOR, None, vec![summary]).y, summary.y);
        assert_eq!(include_rows(EDITOR, None, vec![zoomed]).y, zoomed.y);
        assert_eq!(include_rows(EDITOR, None, vec![pane, arrow, far]), EDITOR);
    }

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

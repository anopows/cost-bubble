//! Locate the free stretch between controls using AX roles and frames only.
use super::{
    ax_attr, ax_bounds, ax_children, ax_children_checked, ax_string, claude_sibling,
    kCFBooleanTrue, CfOwned, Provider, Rect,
};

#[derive(Default)]
pub(super) struct Toolbar {
    popups: Vec<CfOwned>,
    overlay: bool,
}

// Claude's toolbar is a sibling below the text box. Its wrapper can overlap
// the bottom padding of the editor, but the controls themselves must clear it.
fn below_editor(card: Rect, row: Rect) -> bool {
    (row.x - card.x).abs() <= 20.0
        && (row.width - card.width).abs() <= 40.0
        && (26.0..=72.0).contains(&row.height)
        && (-16.0..=12.0).contains(&(row.y - card.max_y()))
        && row.max_y() >= card.max_y() + 26.0
}

fn control_center(provider: Provider, card: Rect, popup: Rect) -> Option<f64> {
    if !(24.0..=48.0).contains(&popup.height) {
        return None;
    }
    let center = popup.mid_y().floor();
    let offset = center - card.max_y();
    let valid = match provider {
        Provider::Claude => (13.0..=45.0).contains(&offset),
        Provider::Antigravity | Provider::T3Code => (-42.0..=-13.0).contains(&offset),
        Provider::Codex => false,
    };
    valid.then_some(center)
}

fn toolbar_slot(card: Rect, center: f64, mut controls: Vec<Rect>) -> Option<Rect> {
    // Keep the top anchored. Two extra points below lower the label center
    // by one point and leave room for the context underline.
    let y = (center - 13.0).round();
    let height = 28.0;
    controls.retain(|r| {
        !r.is_empty()
            && r.y < y + height
            && r.max_y() > y
            && r.max_x() > card.x
            && r.x < card.max_x()
    });
    controls.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut end = controls.first()?.max_x();
    let mut best = None;
    for r in &controls[1..] {
        let left = end.ceil() + 5.0;
        let width = r.x.floor() - 5.0 - left;
        if width >= 60.0 && best.is_none_or(|b: Rect| width > b.width) {
            best = Some(Rect {
                x: left,
                y,
                width,
                height,
            });
        }
        end = end.max(r.max_x());
    }
    best
}

fn picker_role(role: &str) -> bool {
    matches!(
        role,
        "AXMenu"
            | "AXMenuItem"
            | "AXListBox"
            | "AXDialog"
            | "AXSystemDialog"
            | "AXPopover"
            | "AXSheet"
    )
}

enum Measurement {
    Hidden,
    Visible(Option<String>, Option<Rect>),
}

// Wide layout groups span the free space. Measure controls and visible
// leaves only. An incomplete traversal cannot prove that a gap is safe.
fn t3_slot<N>(
    card: Rect,
    mut stack: Vec<N>,
    popups: &mut Vec<N>,
    inspect: impl Fn(&N) -> Measurement,
    children: impl Fn(&N) -> Option<Vec<N>>,
) -> Option<Rect> {
    let mut bounds = Vec::new();
    let mut center = None;
    for _ in 0..128 {
        let Some(node) = stack.pop() else { break };
        let Measurement::Visible(role, rect) = inspect(&node) else {
            continue;
        };
        let rect = rect?;
        if ![rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .all(f64::is_finite)
            || rect.width < 0.
            || rect.height < 0.
        {
            return None;
        }
        // The highest possible popup center is 42 pt above the bottom edge.
        if rect.is_empty()
            || rect.max_y() <= card.max_y() - 55.
            || rect.y >= card.max_y() + 2.
            || rect.max_x() <= card.x
            || rect.x >= card.max_x()
        {
            continue;
        }
        match role?.as_str() {
            "AXTextArea" | "AXWebArea" => continue,
            "AXPopUpButton" | "AXComboBox" => {
                center = center.or_else(|| control_center(Provider::T3Code, card, rect));
                popups.push(node);
            }
            "AXButton" | "AXCheckBox" | "AXRadioButton" | "AXLink" | "AXSwitch"
            | "AXStaticText" | "AXImage" => {}
            _ => {
                let nested = children(&node)?;
                if !nested.is_empty() {
                    stack.extend(nested);
                    continue;
                }
            }
        }
        bounds.push(rect);
    }
    if !stack.is_empty() {
        return None;
    }
    toolbar_slot(card, center.unwrap_or(card.max_y() - 25.), bounds)
}

impl Toolbar {
    pub(super) fn measure(&mut self, provider: Provider, editor: &CfOwned) -> Option<Rect> {
        self.popups.clear();
        let card = ax_bounds(editor)?;
        if provider == Provider::T3Code {
            return t3_slot(
                card,
                ax_children_checked(editor)?,
                &mut self.popups,
                |node| {
                    if ax_attr(node, "AXHidden")
                        .is_some_and(|v| v.as_ptr() == unsafe { kCFBooleanTrue })
                    {
                        return Measurement::Hidden;
                    }
                    Measurement::Visible(ax_string(node, "AXRole"), ax_bounds(node))
                },
                ax_children_checked,
            );
        }
        let children = if provider == Provider::Claude {
            let row = claude_sibling(editor, card, below_editor)?;
            ax_children(&row)
        } else {
            ax_children(editor)
        };

        // Recheck each layout pass. A model name, status or send button can
        // change while the editor itself stays in exactly the same place.
        let mut bounds = Vec::new();
        let mut center = (provider == Provider::Codex).then_some(card.max_y() - 22.0);
        for child in children {
            let Some(rect) = ax_bounds(&child) else {
                continue;
            };
            bounds.push(rect);
            if ax_string(&child, "AXRole").as_deref() == Some("AXPopUpButton") {
                center = center.or_else(|| control_center(provider, card, rect));
                self.popups.push(child);
            }
        }
        toolbar_slot(card, center?, bounds)
    }

    // When Claude's footer fills with folder + branch + model controls, place
    // the same sleek inline chip in the open span of the Session tools header.
    pub(super) fn measure_claude_header(&mut self, bar_el: &CfOwned) -> Option<Rect> {
        self.popups.clear();
        let bar = ax_bounds(bar_el)?;
        if bar.width < 200.0 || !(28.0..=72.0).contains(&bar.height) {
            return None;
        }
        let mut bounds = Vec::new();
        let mut center = None;
        for child in ax_children(bar_el) {
            let Some(rect) = ax_bounds(&child) else {
                continue;
            };
            if rect.is_empty() || rect.width >= bar.width * 0.85 {
                continue;
            }
            bounds.push(rect);
            if center.is_none() && (22.0..=48.0).contains(&rect.height) {
                center = Some(rect.mid_y().floor());
            }
            if ax_string(&child, "AXRole").as_deref() == Some("AXPopUpButton") {
                self.popups.push(child);
            } else {
                for grand in ax_children(&child) {
                    if ax_string(&grand, "AXRole").as_deref() == Some("AXPopUpButton") {
                        self.popups.push(grand);
                    }
                }
            }
        }
        toolbar_slot(bar, center.unwrap_or_else(|| bar.mid_y().floor()), bounds)
    }

    // Electron also renders menus in portals outside the input card. Hit
    // test the provider underneath the overlay, including the floating strip.
    pub(super) fn check_overlay(&mut self, app: &CfOwned, card: Rect, slot: Option<Rect>) {
        let area = slot.unwrap_or(Rect {
            x: card.x,
            y: card.y - 46.,
            width: card.width,
            height: 36.,
        });
        self.overlay = [area.x + 2., area.x + area.width / 2., area.max_x() - 2.]
            .into_iter()
            .any(|x| {
                let mut hit = super::ax_hit(app, x, area.mid_y());
                for _ in 0..10 {
                    let Some(node) = hit else { break };
                    let role = ax_string(&node, "AXRole").unwrap_or_default();
                    if matches!(role.as_str(), "AXWebArea" | "AXApplication") {
                        break;
                    }
                    let subrole = ax_string(&node, "AXSubrole").unwrap_or_default();
                    if picker_role(&role) || picker_role(&subrole) {
                        return true;
                    }
                    hit = ax_attr(&node, "AXParent");
                }
                false
            });
    }

    pub(super) fn menu_open(&self) -> bool {
        self.overlay
            || self.popups.iter().any(|button| {
                ax_attr(button, "AXExpanded")
                    .is_some_and(|v| v.as_ptr() == unsafe { kCFBooleanTrue })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t3_nested_controls_clear_the_gap_and_track_model_width() {
        let card = Rect {
            x: -2200.,
            y: 1310.,
            width: 860.,
            height: 110.,
        };
        let button = |x, width| Rect {
            x,
            y: 1381.,
            width,
            height: 28.,
        };
        let measure = |width| {
            let mut popups = Vec::new();
            let slot = t3_slot(
                card,
                vec![0],
                &mut popups,
                |i| {
                    let (role, bounds) = match i {
                        0 | 1 => ("AXGroup", card),
                        2 => ("AXTextArea", card),
                        3 => ("AXPopUpButton", button(-2150., width)),
                        4 => ("AXButton", button(-1505., 34.)),
                        5 => ("AXComboBox", button(-1460., 80.)),
                        _ => unreachable!(),
                    };
                    Measurement::Visible(Some(role.into()), Some(bounds))
                },
                |i| match i {
                    0 => Some(vec![1, 2]),
                    1 => Some(vec![3, 4, 5]),
                    _ => panic!("must prune editor and buttons"),
                },
            );
            assert_eq!(popups, [5, 3]);
            slot
        };
        assert_eq!(
            measure(212.),
            Some(Rect {
                x: -1933.,
                y: 1382.,
                width: 423.,
                height: 28.
            })
        );
        assert_eq!(measure(240.).unwrap().width, 395.);
        assert_eq!(measure(575.).unwrap().width, 60.);
        assert!(measure(576.).is_none());
    }

    #[test]
    fn t3_unreadable_controls_and_subtrees_force_floating_placement() {
        let card = Rect {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 100.,
        };
        let button = |x| Rect {
            x,
            y: 60.,
            width: 40.,
            height: 30.,
        };
        let measure = |candidate| {
            t3_slot(
                card,
                vec![0, 1, 2],
                &mut Vec::new(),
                |node| match node {
                    0 => Measurement::Visible(Some("AXButton".into()), Some(button(0.))),
                    1 => Measurement::Visible(Some("AXButton".into()), Some(button(360.))),
                    _ => match candidate {
                        "hidden" => Measurement::Hidden,
                        "empty" => Measurement::Visible(
                            None,
                            Some(Rect {
                                width: 0.,
                                ..button(180.)
                            }),
                        ),
                        "above" => Measurement::Visible(
                            None,
                            Some(Rect {
                                y: 0.,
                                ..button(180.)
                            }),
                        ),
                        "bounds" => Measurement::Visible(Some("AXButton".into()), None),
                        "role" => Measurement::Visible(None, Some(button(180.))),
                        "children" => Measurement::Visible(Some("AXGroup".into()), Some(card)),
                        _ => unreachable!(),
                    },
                },
                |_| None,
            )
        };
        for kind in ["role", "bounds", "children"] {
            assert!(measure(kind).is_none(), "{kind}");
        }
        for kind in ["hidden", "empty", "above"] {
            assert_eq!(measure(kind).unwrap().width, 310., "{kind}");
        }
    }

    #[test]
    fn t3_yields_to_overlay_pickers() {
        for role in ["AXMenu", "AXDialog", "AXListBox"] {
            let toolbar = Toolbar {
                overlay: picker_role(role),
                ..Default::default()
            };
            assert!(toolbar.menu_open());
        }
        assert!(!picker_role("AXGroup"));
    }

    #[test]
    fn claude_uses_the_sibling_row_below_the_input() {
        let card = Rect {
            x: 495.,
            y: 863.,
            width: 590.,
            height: 50.,
        };
        let row = Rect {
            x: 486.,
            y: 903.,
            width: 608.,
            height: 53.,
        };
        assert!(below_editor(card, row));
        assert!(!below_editor(card, Rect { y: 810., ..row }));
        let button = |x, width| Rect {
            x,
            y: 921.,
            width,
            height: 27.,
        };
        let center = control_center(Provider::Claude, card, button(609., 73.)).unwrap();
        assert!(control_center(
            Provider::Claude,
            card,
            Rect {
                y: 873.,
                ..button(504., 31.)
            }
        )
        .is_none());
        let gap = toolbar_slot(
            card,
            center,
            vec![
                button(506., 99.),
                button(609., 73.),
                button(926., 117.),
                button(1043., 35.),
            ],
        );
        assert_eq!(
            gap,
            Some(Rect {
                x: 687.,
                y: 921.,
                width: 234.,
                height: 28.
            })
        );

        // Centered new-session composer has a 31 pt sibling row 9 pt below the card.
        let draft_card = Rect {
            x: 606.,
            y: 432.,
            width: 719.,
            height: 113.,
        };
        let draft_row = Rect {
            x: 606.,
            y: 554.,
            width: 719.,
            height: 31.,
        };
        assert!(below_editor(draft_card, draft_row));
        let draft_btn = |x, width| Rect {
            x,
            y: 554.,
            width,
            height: 31.,
        };
        let draft_center = control_center(Provider::Claude, draft_card, draft_btn(613., 196.)).unwrap();
        let draft_gap = toolbar_slot(
            draft_card,
            draft_center,
            vec![
                draft_btn(613., 196.),
                draft_btn(813., 104.),
                Rect { x: 812., y: 552., width: 1., height: 2. },
                draft_btn(1141., 172.),
            ],
        );
        assert_eq!(
            draft_gap,
            Some(Rect {
                x: 922.,
                y: 556.,
                width: 214.,
                height: 28.,
            })
        );

        // When a git branch fills the footer, Session tools in the header bar
        // supplies an inline slot between the title menu and right-side actions.
        let header = Rect { x: 460., y: 33., width: 485., height: 50. };
        let title_group = Rect { x: 469., y: 42., width: 225., height: 31. };
        let actions = Rect { x: 844., y: 42., width: 92., height: 31. };
        assert_eq!(
            toolbar_slot(header, title_group.mid_y().floor(), vec![title_group, actions]),
            Some(Rect {
                x: 699.,
                y: 44.,
                width: 140.,
                height: 28.,
            })
        );
    }

    #[test]
    fn antigravity_tracks_the_bottom_controls_as_the_input_grows() {
        let button = |x, width| Rect {
            x,
            y: 885.,
            width,
            height: 34.,
        };
        for growth in [0., 51., 132.] {
            let card = Rect {
                x: 425.,
                y: 830. - growth,
                width: 919.,
                height: 97. + growth,
            };
            let center = control_center(Provider::Antigravity, card, button(466., 192.)).unwrap();
            let field = Rect {
                x: 430.,
                y: 835. - growth,
                width: 910.,
                height: 48. + growth,
            };
            let controls = vec![
                button(432., 34.),
                button(466., 192.),
                field,
                button(1173., 88.),
                button(1262., 35.),
                button(1303., 34.),
            ];
            assert_eq!(
                toolbar_slot(card, center, controls),
                Some(Rect {
                    x: 663.,
                    y: 889.,
                    width: 505.,
                    height: 28.
                })
            );
        }
    }

    #[test]
    fn reject_obstructions_even_when_they_only_cross_the_edge() {
        let card = Rect {
            x: 0.,
            y: 0.,
            width: 355.,
            height: 100.,
        };
        let left = Rect {
            x: 0.,
            y: 60.,
            width: 100.,
            height: 32.,
        };
        let right = Rect { x: 220., ..left };
        let badge = Rect {
            x: 150.,
            y: 90.,
            width: 24.,
            height: 12.,
        };
        assert!(toolbar_slot(card, 76., vec![left, right, badge]).is_none());
    }

    #[test]
    fn inline_slot_clears_status_icon_and_both_button_groups() {
        let card = Rect {
            x: 323.,
            y: 842.,
            width: 552.,
            height: 98.,
        };
        let button = |x, width| Rect {
            x,
            y: 904.,
            width,
            height: 28.,
        };
        let mut controls = vec![
            button(640., 155.),
            button(331., 28.),
            button(359., 112.),
            button(803., 28.),
            button(839., 28.),
            Rect {
                x: 620.,
                y: 910.,
                width: 17.,
                height: 16.,
            },
            Rect {
                x: 335.,
                y: 856.,
                width: 528.,
                height: 40.,
            },
        ];
        let slot = toolbar_slot(card, card.max_y() - 22.0, controls.clone()).unwrap();
        assert_eq!(
            slot,
            Rect {
                x: 476.,
                y: 905.,
                width: 139.,
                height: 28.
            }
        );
        controls.push(button(510., 90.));
        assert!(toolbar_slot(card, card.max_y() - 22.0, controls).is_none());
        assert!(toolbar_slot(card, card.max_y() - 22.0, vec![button(640., 155.)]).is_none());
    }
}

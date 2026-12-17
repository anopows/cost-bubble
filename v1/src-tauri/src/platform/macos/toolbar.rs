//! Locate the free stretch between controls using AX roles and frames only.
use super::{ax_attr, ax_bounds, ax_children, ax_string, kCFBooleanTrue, CfOwned, Provider, Rect};

#[derive(Default)]
pub(super) struct Toolbar {
    popups: Vec<CfOwned>,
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
        Provider::Antigravity => (-42.0..=-13.0).contains(&offset),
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
        !r.is_empty() && r.y < y + height && r.max_y() > y && r.max_x() > card.x && r.x < card.max_x()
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

impl Toolbar {
    pub(super) fn measure(&mut self, provider: Provider, editor: &CfOwned) -> Option<Rect> {
        self.popups.clear();
        let card = ax_bounds(editor)?;
        let children = if provider == Provider::Claude {
            let parent = ax_attr(editor, "AXParent")?;
            let row = ax_children(&parent)
                .into_iter()
                .find(|n| n != editor && ax_bounds(n).is_some_and(|r| below_editor(card, r)))?;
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

    pub(super) fn menu_open(&self) -> bool {
        self.popups.iter().any(|button| {
            ax_attr(button, "AXExpanded").is_some_and(|v| v.as_ptr() == unsafe { kCFBooleanTrue })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

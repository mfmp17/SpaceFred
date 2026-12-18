use std::collections::HashMap;

use crate::{
    Axis, BindingState, Direction, PhysicalWindowId, Rect, Slot, SlotId, config::LayoutMode,
};

use super::{Child, LayoutTree, Node};

fn slot(id: u64) -> Slot {
    Slot {
        id: SlotId(id),
        binding: BindingState::Bound(PhysicalWindowId {
            app: crate::AppInstanceId {
                pid: id as i32,
                launched_at: 1,
            },
            window_id: id as u32,
        }),
    }
}

fn five_app_ultrawide_tree() -> (LayoutTree, HashMap<SlotId, &'static str>, Rect) {
    let output = Rect {
        x: 0,
        y: 0,
        width: 5120,
        height: 1440,
    };
    let bundles = HashMap::from([
        (SlotId(1), "com.example.Aside"),
        (SlotId(2), "com.example.Slack"),
        (SlotId(3), "com.example.Zed"),
        (SlotId(4), "com.example.Rex"),
        (SlotId(5), "com.example.Zen"),
    ]);
    let tree = LayoutTree {
        root: Node::Split {
            axis: Axis::Horizontal,
            auto_axis: false,
            children: vec![
                Child {
                    weight: 1024,
                    node: Node::Split {
                        axis: Axis::Vertical,
                        auto_axis: false,
                        children: vec![
                            Child {
                                weight: 576,
                                node: Node::Leaf(SlotId(1)),
                            },
                            Child {
                                weight: 864,
                                node: Node::Leaf(SlotId(2)),
                            },
                        ],
                    },
                },
                Child {
                    weight: 1536,
                    node: Node::Leaf(SlotId(3)),
                },
                Child {
                    weight: 1280,
                    node: Node::Leaf(SlotId(4)),
                },
                Child {
                    weight: 1280,
                    node: Node::Leaf(SlotId(5)),
                },
            ],
        },
    };
    (tree, bundles, output)
}

#[test]
fn each_departing_tile_in_a_five_app_nested_layout_returns_to_its_exact_frame() {
    let (original, bundles, output) = five_app_ultrawide_tree();
    let expected: HashMap<SlotId, Rect> = original.placements(output).into_iter().collect();

    for departed in [SlotId(1), SlotId(2), SlotId(3), SlotId(4), SlotId(5)] {
        let remembered = original
            .remember_tile(departed, &bundles)
            .expect("remembered");
        let mut tree = original.clone();
        let remaining_slots: Vec<Slot> = [1, 2, 3, 4, 5]
            .into_iter()
            .filter(|&id| SlotId(id) != departed)
            .map(slot)
            .collect();
        assert!(tree.sync_near(
            Axis::Horizontal,
            &remaining_slots,
            Some(remaining_slots[0].id),
            LayoutMode::Dwindle,
            output,
        ));

        let live_bundles: HashMap<SlotId, &str> = remaining_slots
            .iter()
            .map(|s| (s.id, bundles[&s.id]))
            .collect();
        assert!(
            tree.insert_remembered(departed, &remembered, &live_bundles),
            "departed={departed:?}"
        );
        let all_slots: Vec<Slot> = (1..=5).map(slot).collect();
        tree.validate(&all_slots).unwrap();

        let restored: HashMap<SlotId, Rect> = tree.placements(output).into_iter().collect();
        for (&id, &want) in &expected {
            let got = restored[&id];
            assert!(
                got.approximately_equals(want, 1),
                "departed={departed:?} slot={id:?} got={got:?} want={want:?}"
            );
        }
    }
}

#[test]
fn rebuilding_a_five_app_nested_layout_from_empty_converges_under_scrambled_orders() {
    let (original, bundles, output) = five_app_ultrawide_tree();
    let expected: HashMap<SlotId, Rect> = original.placements(output).into_iter().collect();
    let tiles: HashMap<SlotId, _> = (1..=5)
        .map(|id| {
            let s = SlotId(id);
            (s, original.remember_tile(s, &bundles).unwrap())
        })
        .collect();

    let orders = [
        [1, 2, 3, 4, 5],
        [5, 4, 3, 2, 1],
        [5, 2, 4, 1, 3],
        [1, 2, 5, 3, 4],
        [5, 1, 2, 4, 3],
        [3, 5, 1, 4, 2],
    ];
    for order in orders {
        let mut tree = LayoutTree::default();
        let mut present: Vec<Slot> = Vec::new();
        for id in order {
            let s = slot(id);
            present.push(s.clone());
            let recalled = HashMap::from([(s.id, &tiles[&s.id])]);
            let live_bundles: HashMap<SlotId, &str> =
                present.iter().map(|p| (p.id, bundles[&p.id])).collect();
            assert!(tree.sync_shown_with_recalled(
                Axis::Horizontal,
                &present,
                present.first().map(|p| p.id),
                LayoutMode::Dwindle,
                output,
                None,
                &recalled,
                &live_bundles,
            ));
            tree.validate(&present).unwrap();
        }
        let restored: HashMap<SlotId, Rect> = tree.placements(output).into_iter().collect();
        for (&id, &want) in &expected {
            let got = restored[&id];
            assert!(
                got.approximately_equals(want, 1),
                "order={order:?} slot={id:?} got={got:?} want={want:?}"
            );
        }
    }
}

#[test]
fn nested_binary_dwindle_tree_preserves_inner_split_and_weights_on_relaunch() {
    let output = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let bundles = HashMap::from([
        (SlotId(1), "com.example.Left"),
        (SlotId(2), "com.example.Mid"),
        (SlotId(3), "com.example.Right"),
    ]);
    // Split(H, [Left(50%), Split(H, [Mid(60% of right = 30%), Right(40% of right = 20%)])])
    let original = LayoutTree {
        root: Node::Split {
            axis: Axis::Horizontal,
            auto_axis: true,
            children: vec![
                Child {
                    weight: 1280,
                    node: Node::Leaf(SlotId(1)),
                },
                Child {
                    weight: 1280,
                    node: Node::Split {
                        axis: Axis::Horizontal,
                        auto_axis: true,
                        children: vec![
                            Child {
                                weight: 768,
                                node: Node::Leaf(SlotId(2)),
                            },
                            Child {
                                weight: 512,
                                node: Node::Leaf(SlotId(3)),
                            },
                        ],
                    },
                },
            ],
        },
    };
    let expected: HashMap<SlotId, Rect> = original.placements(output).into_iter().collect();
    let mid_tile = original.remember_tile(SlotId(2), &bundles).unwrap();

    let mut tree = original.clone();
    let remaining = vec![slot(1), slot(3)];
    tree.sync_near(
        Axis::Horizontal,
        &remaining,
        Some(SlotId(1)),
        LayoutMode::Dwindle,
        output,
    );
    let live_bundles = HashMap::from([
        (SlotId(1), "com.example.Left"),
        (SlotId(3), "com.example.Right"),
    ]);
    assert!(tree.insert_remembered(SlotId(2), &mid_tile, &live_bundles));
    tree.validate(&[slot(1), slot(2), slot(3)]).unwrap();

    let restored: HashMap<SlotId, Rect> = tree.placements(output).into_iter().collect();
    for (&id, &want) in &expected {
        assert!(restored[&id].approximately_equals(want, 1));
    }
}

#[test]
fn missing_neighbors_fall_back_so_caller_splits_the_focused_tile() {
    let (original, bundles, _) = five_app_ultrawide_tree();
    let rex_tile = original.remember_tile(SlotId(4), &bundles).unwrap();

    let mut unrelated = LayoutTree::flat(Axis::Horizontal, [SlotId(10), SlotId(11)]);
    assert!(unrelated.move_relative(SlotId(11), SlotId(10), Direction::Right));
    let unrelated_bundles = HashMap::from([
        (SlotId(10), "com.example.Browser"),
        (SlotId(11), "com.example.Mail"),
    ]);
    assert!(!unrelated.insert_remembered(SlotId(4), &rex_tile, &unrelated_bundles));
}

#[test]
fn a_same_app_pair_returning_together_keeps_its_order() {
    // Two Brave windows side by side; the right one went into native
    // fullscreen, then both left and came back in one change (#947).
    let output = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let bundles = HashMap::from([
        (SlotId(1), "com.brave.Browser"),
        (SlotId(2), "com.brave.Browser"),
    ]);
    let original = LayoutTree {
        root: Node::Split {
            axis: Axis::Horizontal,
            auto_axis: true,
            children: vec![
                Child {
                    weight: 1,
                    node: Node::Leaf(SlotId(1)),
                },
                Child {
                    weight: 1,
                    node: Node::Leaf(SlotId(2)),
                },
            ],
        },
    };
    let expected: HashMap<SlotId, Rect> = original.placements(output).into_iter().collect();
    let right_tile = original.remember_tile(SlotId(2), &bundles).unwrap();

    // Only the fullscreen window has a remembered place, and it is listed first.
    let returning = [slot(2), slot(1)];
    let recalled = HashMap::from([(SlotId(2), &right_tile)]);
    let mut tree = LayoutTree::default();
    assert!(tree.sync_shown_with_recalled(
        Axis::Horizontal,
        &returning,
        None,
        LayoutMode::Dwindle,
        output,
        None,
        &recalled,
        &bundles,
    ));
    tree.validate(&returning).unwrap();
    let restored: HashMap<SlotId, Rect> = tree.placements(output).into_iter().collect();
    for (&id, &want) in &expected {
        assert!(
            restored[&id].approximately_equals(want, 1),
            "slot={id:?} got={:?} want={want:?}",
            restored[&id]
        );
    }
}

type Placements = Vec<(SlotId, Rect)>;

/// Recalls C into `[A | (B over C)]`, closes A, and returns B and C's frames.
fn recall_then_close_left(inner_auto: bool) -> (Placements, Placements) {
    let output = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1410,
    };
    let mode = LayoutMode::Dwindle;
    let bundles = HashMap::from([
        (SlotId(1), "com.example.A"),
        (SlotId(2), "com.example.B"),
        (SlotId(3), "com.example.C"),
    ]);
    let leaf = |id| Child {
        weight: 1,
        node: Node::Leaf(SlotId(id)),
    };
    let original = LayoutTree {
        root: Node::Split {
            axis: Axis::Horizontal,
            auto_axis: true,
            children: vec![
                leaf(1),
                Child {
                    weight: 1,
                    node: Node::Split {
                        axis: Axis::Vertical,
                        auto_axis: inner_auto,
                        children: vec![leaf(2), leaf(3)],
                    },
                },
            ],
        },
    };
    let remembered = original.remember_tile(SlotId(3), &bundles).unwrap();
    let mut control = original.clone();
    control.sync_near(
        Axis::Horizontal,
        &[slot(2), slot(3)],
        Some(SlotId(2)),
        mode,
        output,
    );

    let mut recalled = original.clone();
    recalled.sync_near(
        Axis::Horizontal,
        &[slot(1), slot(2)],
        Some(SlotId(2)),
        mode,
        output,
    );
    assert!(recalled.sync_shown_with_recalled(
        Axis::Horizontal,
        &[slot(1), slot(2), slot(3)],
        Some(SlotId(2)),
        mode,
        output,
        None,
        &HashMap::from([(SlotId(3), &remembered)]),
        &bundles,
    ));
    assert_eq!(recalled.placements(output), original.placements(output));
    recalled.sync_near(
        Axis::Horizontal,
        &[slot(2), slot(3)],
        Some(SlotId(2)),
        mode,
        output,
    );
    (control.placements(output), recalled.placements(output))
}

#[test]
fn recalled_splits_keep_their_automatic_or_manual_origin() {
    let (control, recalled) = recall_then_close_left(true);
    assert_eq!(recalled, control);
    assert_eq!(recalled[1].1.y, 0, "auto split re-orients into columns");

    let (control, recalled) = recall_then_close_left(false);
    assert_eq!(recalled, control);
    assert_eq!(recalled[1].1.x, 0, "manual split stays as rows");
}

// SPDX-License-Identifier: MIT
//! The nodes that move the bones of a model in the inspector: what each asks for, and the pair that
//! stands a body on its feet.

use crate::inspector::{between, spec, Field, Section};
use orbe_core::{Handle, Variant};
use orbe_scene::{Node, SceneError, SceneTree};

/// The node that takes a hand to a node or a foot to the ground.
pub const LIMB: &str = "TwoBoneIK3D";
/// The node that turns a head to a node.
pub const LOOK: &str = "LookAtModifier3D";

/// What the inspector offers for one of them.
pub fn section(kind: &str) -> Option<Section> {
    let none = || Variant::Str(String::new());
    let on = || spec("active", "Active", Field::Bool, Variant::Bool(true));
    let amount = || {
        spec(
            "influence",
            "Amount",
            between(0.0, 1.0, 0.005),
            Variant::Float(1.0),
        )
    };
    match kind {
        LIMB => Some(Section {
            title: "Hand or foot",
            specs: vec![
                spec("bone_name", "Bone", Field::Bone, none()),
                spec(
                    "target_kind",
                    "Goes to",
                    Field::Choice(&[("", "A node"), ("ground", "The ground")]),
                    none(),
                ),
                spec("target_node", "Node", Field::Place, none()),
                spec(
                    "target_turns",
                    "Turns like it",
                    Field::Bool,
                    Variant::Bool(false),
                ),
                spec("pole_node", "Bends towards", Field::Place, none()),
                spec(
                    "ground_reach",
                    "Up to",
                    between(0.0, 100.0, 0.01),
                    Variant::Float(0.5),
                ),
                amount(),
                on(),
            ],
        }),
        LOOK => Some(Section {
            title: "Look",
            specs: vec![
                spec("bone_name", "Bone", Field::Bone, none()),
                spec("target_node", "Looks at", Field::Place, none()),
                spec(
                    "look_limit",
                    "At most",
                    Field::Angle,
                    Variant::Float(70.0_f64.to_radians()),
                ),
                spec("look_bones", "Bones that turn", Field::Int, Variant::Int(2)),
                amount(),
                on(),
            ],
        }),
        _ => None,
    }
}

/// Whether the property matters: the ground asks for nothing a node does, and the other way round.
pub fn relevant(key: &str, tree: &SceneTree, h: Handle<Node>) -> bool {
    let ground = lands(tree, h);
    match key {
        "target_node" | "target_turns" | "pole_node" => !ground,
        "ground_reach" => ground,
        _ => true,
    }
}

fn lands(tree: &SceneTree, h: Handle<Node>) -> bool {
    matches!(tree.property(h, "target_kind"), Some(Variant::Str(s)) if s == "ground")
}

/// Whether the model `h` already has a foot on the ground.
pub fn stands(tree: &SceneTree, h: Handle<Node>) -> bool {
    tree.node(h).is_some_and(|node| {
        let mut children = node.children().iter();
        children.any(|&c| tree.node(c).map(Node::kind) == Some(LIMB) && lands(tree, c))
    })
}

/// The nodes that stand a model with these feet on the ground.
pub fn feet(bones: &[&str]) -> Result<SceneTree, SceneError> {
    let mut set = SceneTree::new("Feet", "Node3D")?;
    let root = set.root();
    for (name, bone) in ["LeftFoot", "RightFoot"].into_iter().zip(bones) {
        let foot = set.add_child(root, name, LIMB)?;
        for (key, value) in [("bone_name", *bone), ("target_kind", "ground")] {
            set.set_property(foot, key, Variant::Str(value.into()))?;
        }
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_stands_on_two_feet_that_ask_only_for_the_ground() {
        let mut tree = SceneTree::new("World", "Node3D").unwrap();
        let hero = tree
            .add_child(tree.root(), "Hero", "MeshInstance3D")
            .unwrap();
        assert!(!stands(&tree, hero));
        let set = feet(&["foot_l", "foot_r"]).unwrap();
        for &foot in set.node(set.root()).unwrap().children() {
            assert!(section(set.node(foot).unwrap().kind()).is_some());
            assert!(relevant("ground_reach", &set, foot));
            assert!(!relevant("target_node", &set, foot) && !relevant("pole_node", &set, foot));
        }
        let hand = tree.add_child(hero, "Hand", LIMB).unwrap();
        // A hand that goes to a node is no foot.
        assert!(!stands(&tree, hero) && relevant("target_node", &tree, hand));
        tree.set_property(hand, "target_kind", Variant::Str("ground".into()))
            .unwrap();
        assert!(stands(&tree, hero));
    }
}

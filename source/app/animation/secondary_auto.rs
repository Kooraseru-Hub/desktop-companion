//! Shared name and hierarchy classification for automatic secondary motion.
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Hair,
    Skirt,
    Cape,
    Jacket,
    Accessory,
}

impl Family {
    pub(crate) fn settings(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Hair => ("auto.hair", "Hair (automatic)", "standard.hair"),
            Self::Skirt => ("auto.skirt", "Skirt (automatic)", "standard.skirt"),
            Self::Cape => ("auto.cape", "Cape and mantle (automatic)", "standard.cape"),
            Self::Jacket => (
                "auto.jacket",
                "Jacket and sleeves (automatic)",
                "standard.cape",
            ),
            Self::Accessory => (
                "auto.accessory",
                "Hanging accessories (automatic)",
                "standard.hair",
            ),
        }
    }
}

pub(crate) struct Node<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub parent: Option<&'a str>,
    pub eligible: bool,
}

pub(crate) struct Edge {
    pub node: String,
    pub tail: String,
    pub family: Family,
}

fn family(name: &str) -> Option<Family> {
    let name = name.to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|term| name.contains(term));
    if has(&["handle", "helper", "control", "_ik", "twist", "collider"]) {
        return None;
    }
    if has(&["skirt", "dress", "スカート", "ドレス"]) {
        Some(Family::Skirt)
    } else if has(&["mantle", "cape", "cloak", "マント", "ケープ"]) {
        Some(Family::Cape)
    } else if has(&["hair", "髪", "前髪", "後髪"]) {
        Some(Family::Hair)
    } else if has(&["jacket", "coat", "sleeve", "上着", "袖"]) {
        Some(Family::Jacket)
    } else if has(&["tassel", "ribbon", "pendant", "リボン", "房"])
        || (has(&["hat", "帽子"]) && has(&["chain", "hang", "dangle"]))
    {
        Some(Family::Accessory)
    } else {
        None
    }
}

pub(crate) fn detect(nodes: &[Node<'_>]) -> Vec<Edge> {
    let families: HashMap<_, _> = nodes
        .iter()
        .filter(|node| node.eligible)
        .filter_map(|node| family(node.name).map(|family| (node.id, family)))
        .collect();
    let mut edges: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let parent = node.parent?;
            let family = *families.get(node.id)?;
            (families.get(parent) == Some(&family)).then(|| Edge {
                node: parent.to_owned(),
                tail: node.id.to_owned(),
                family,
            })
        })
        .collect();
    edges.sort_by(|a, b| (&a.node, &a.tail).cmp(&(&b.node, &b.tail)));
    edges
}

#[cfg(test)]
#[test]
fn detects_doll_chains_without_handles_or_rigid_hats() {
    let nodes = [
        Node {
            id: "0",
            name: "Hip",
            parent: None,
            eligible: false,
        },
        Node {
            id: "1",
            name: "Sp_Hi_MSkirt0_B_00",
            parent: Some("0"),
            eligible: true,
        },
        Node {
            id: "2",
            name: "Sp_Hi_MSkirt0_B_01",
            parent: Some("1"),
            eligible: true,
        },
        Node {
            id: "3",
            name: "Sp_Hi_MSkirt0_B_Handle",
            parent: Some("2"),
            eligible: true,
        },
        Node {
            id: "4",
            name: "Hat",
            parent: Some("0"),
            eligible: true,
        },
        Node {
            id: "5",
            name: "HatAnchor",
            parent: Some("4"),
            eligible: true,
        },
    ];
    let result = detect(&nodes);
    assert_eq!(result.len(), 1);
    assert_eq!((&*result[0].node, &*result[0].tail), ("1", "2"));
}

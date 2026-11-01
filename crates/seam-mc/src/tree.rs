//! The command tree of Java Edition 26.3 and the registries the compiler
//! checks ids against (design 3.11, #13). Both are written by
//! `tools/gamedata.py` from the server jar's data generator into
//! `data/<version>/` and embedded here; neither is edited by hand.
//!
//! The tree is Brigadier's: a root whose children are the commands, each
//! node a literal or an argument with its parser and optional properties,
//! `executable` when a command may end at it, and `redirect`, the path of
//! the node whose children continue the command (`execute as <targets>`
//! redirects to `execute`). Brigadier cannot record a redirect to the root,
//! so `execute run` and `return run` come out as literals with neither
//! children nor a redirect; [`Node::continues_at_root`] names that case.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

/// The game version the embedded data describes.
pub const GAME_VERSION: &str = "26.3";

const COMMANDS_JSON: &str = include_str!("../data/26.3/commands.json");
const REGISTRIES_JSON: &str = include_str!("../data/26.3/registries.json");

/// Where the embedded data came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub game_version: String,
    pub jar_sha1: String,
    pub generated: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Root,
    Literal,
    Argument {
        /// The parser id, `brigadier:integer`, `minecraft:entity`, ...
        parser: String,
        /// The parser's properties, when it has any: `min`/`max` for a
        /// number, `type` and `amount` for an entity, `registry` for a
        /// resource.
        properties: Option<Value>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub executable: bool,
    /// The path, from the root, of the node whose children follow this one.
    pub redirect: Option<Vec<String>>,
    pub children: BTreeMap<String, Node>,
}

impl Node {
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.get(name)
    }

    /// The names of the literal children, in order.
    pub fn literals(&self) -> impl Iterator<Item = &str> {
        self.children
            .iter()
            .filter(|(_, node)| node.kind == NodeKind::Literal)
            .map(|(name, _)| name.as_str())
    }

    /// The argument children: their names and nodes, in order.
    pub fn arguments(&self) -> impl Iterator<Item = (&str, &Node)> {
        self.children
            .iter()
            .filter(|(_, node)| matches!(node.kind, NodeKind::Argument { .. }))
            .map(|(name, node)| (name.as_str(), node))
    }

    /// The parser of an argument node.
    pub fn parser(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Argument { parser, .. } => Some(parser),
            _ => None,
        }
    }

    /// A string property of an argument node (`amount`, `type`, `registry`).
    pub fn property(&self, key: &str) -> Option<&str> {
        match &self.kind {
            NodeKind::Argument {
                properties: Some(properties),
                ..
            } => properties.get(key).and_then(Value::as_str),
            _ => None,
        }
    }

    /// A numeric property of an argument node (`min`, `max`).
    pub fn number_property(&self, key: &str) -> Option<f64> {
        match &self.kind {
            NodeKind::Argument {
                properties: Some(properties),
                ..
            } => properties.get(key).and_then(Value::as_f64),
            _ => None,
        }
    }

    /// `execute run` and `return run`: a literal that neither ends the
    /// command nor leads anywhere in the data, because Brigadier cannot
    /// record its redirect to the root. The command continues as a new
    /// command.
    pub fn continues_at_root(&self) -> bool {
        self.kind == NodeKind::Literal
            && self.children.is_empty()
            && self.redirect.is_none()
            && !self.executable
    }
}

#[derive(Debug)]
pub struct Tree {
    pub source: Source,
    pub root: Node,
}

impl Tree {
    /// The node a `redirect` path names, from the root.
    pub fn at(&self, path: &[String]) -> Option<&Node> {
        let mut node = &self.root;
        for name in path {
            node = node.child(name)?;
        }
        Some(node)
    }

    /// The children that follow `node`: its own, or those of the node it
    /// redirects to.
    pub fn following(&self, node: &Node) -> Option<&Node> {
        match &node.redirect {
            Some(path) => self.at(path),
            None => None,
        }
    }
}

/// The registries the compiler checks ids against: each a sorted list of
/// full ids, `minecraft:stone`.
#[derive(Debug)]
pub struct Registries {
    pub source: Source,
    entries: BTreeMap<String, Vec<String>>,
}

impl Registries {
    /// Whether the compiler holds this registry at all. The data-driven
    /// registries (enchantments, damage types, biomes, ...) are not held,
    /// and an id in one of them is never checked.
    pub fn holds(&self, registry: &str) -> bool {
        self.entries.contains_key(&qualified(registry))
    }

    /// Whether `id` is an entry of `registry`; a bare id is `minecraft:`.
    pub fn contains(&self, registry: &str, id: &str) -> bool {
        let id = qualified(id);
        self.entries
            .get(&qualified(registry))
            .is_some_and(|entries| entries.binary_search(&id).is_ok())
    }

    pub fn entries(&self, registry: &str) -> Option<&[String]> {
        self.entries.get(&qualified(registry)).map(Vec::as_slice)
    }
}

/// `stone` as `minecraft:stone`; an id with a namespace stays as it is.
pub fn qualified(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

/// The embedded command tree, parsed once.
pub fn tree() -> &'static Tree {
    static TREE: OnceLock<Tree> = OnceLock::new();
    TREE.get_or_init(|| {
        let value: Value =
            serde_json::from_str(COMMANDS_JSON).expect("the embedded command tree is valid JSON");
        Tree {
            source: source(&value),
            root: node(&value["tree"]),
        }
    })
}

/// The embedded registries, parsed once.
pub fn registries() -> &'static Registries {
    static REGISTRIES: OnceLock<Registries> = OnceLock::new();
    REGISTRIES.get_or_init(|| {
        let value: Value =
            serde_json::from_str(REGISTRIES_JSON).expect("the embedded registries are valid JSON");
        let entries = value["registries"]
            .as_object()
            .expect("registries is an object")
            .iter()
            .map(|(name, ids)| {
                let mut ids: Vec<String> = ids
                    .as_array()
                    .expect("a registry is an array")
                    .iter()
                    .map(|id| id.as_str().expect("an id is a string").to_owned())
                    .collect();
                ids.sort();
                (name.clone(), ids)
            })
            .collect();
        Registries {
            source: source(&value),
            entries,
        }
    })
}

fn source(value: &Value) -> Source {
    let text = |key: &str| value["_source"][key].as_str().unwrap_or("").to_owned();
    Source {
        game_version: text("game_version"),
        jar_sha1: text("jar_sha1"),
        generated: text("generated"),
    }
}

fn node(value: &Value) -> Node {
    let kind = match value["type"].as_str() {
        Some("root") => NodeKind::Root,
        Some("argument") => NodeKind::Argument {
            parser: value["parser"]
                .as_str()
                .expect("an argument has a parser")
                .to_owned(),
            properties: value.get("properties").cloned(),
        },
        _ => NodeKind::Literal,
    };
    let redirect = value.get("redirect").and_then(Value::as_array).map(|path| {
        path.iter()
            .map(|name| name.as_str().expect("a redirect names nodes").to_owned())
            .collect()
    });
    let children = value
        .get("children")
        .and_then(Value::as_object)
        .map(|children| {
            children
                .iter()
                .map(|(name, child)| (name.clone(), node(child)))
                .collect()
        })
        .unwrap_or_default();
    Node {
        kind,
        executable: value["executable"].as_bool().unwrap_or(false),
        redirect,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_describes_the_release() {
        let tree = tree();
        assert_eq!(tree.source.game_version, GAME_VERSION);
        assert_eq!(tree.source.jar_sha1.len(), 40);
        assert_eq!(tree.root.kind, NodeKind::Root);
        assert_eq!(tree.root.children.len(), 94);
        for command in ["execute", "kill", "tellraw", "xp", "tp"] {
            assert!(tree.root.child(command).is_some(), "{command}");
        }
        assert!(tree.root.child("pulse").is_none());
    }

    #[test]
    fn redirects_follow_the_report() {
        let tree = tree();
        let execute = tree.root.child("execute").unwrap();
        // `execute as <targets>` continues with `execute`'s children.
        let targets = execute.child("as").unwrap().child("targets").unwrap();
        assert_eq!(targets.parser(), Some("minecraft:entity"));
        assert_eq!(targets.property("amount"), Some("multiple"));
        assert_eq!(
            targets.redirect.as_deref(),
            Some(&["execute".to_owned()][..])
        );
        assert!(std::ptr::eq(tree.following(targets).unwrap(), execute));
        // `tp` is `teleport`.
        let tp = tree.root.child("tp").unwrap();
        assert_eq!(tp.redirect.as_deref(), Some(&["teleport".to_owned()][..]));
        // `execute run` and `return run` are the root redirects Brigadier
        // cannot record; nothing else is.
        assert!(execute.child("run").unwrap().continues_at_root());
        assert!(
            tree.root
                .child("return")
                .unwrap()
                .child("run")
                .unwrap()
                .continues_at_root()
        );
        fn count(node: &Node) -> usize {
            usize::from(node.continues_at_root()) + node.children.values().map(count).sum::<usize>()
        }
        assert_eq!(count(&tree.root), 2);
        // A condition may end the command or go on.
        let entities = execute
            .child("if")
            .unwrap()
            .child("entity")
            .unwrap()
            .child("entities")
            .unwrap();
        assert!(entities.executable);
        assert_eq!(
            entities.redirect.as_deref(),
            Some(&["execute".to_owned()][..])
        );
    }

    #[test]
    fn registries_hold_the_code_defined_ones() {
        let registries = registries();
        assert!(registries.holds("minecraft:item"));
        assert!(registries.holds("entity_type"));
        assert!(!registries.holds("minecraft:enchantment"));
        assert!(registries.contains("minecraft:item", "minecraft:diamond"));
        assert!(registries.contains("item", "diamond"));
        assert!(!registries.contains("minecraft:item", "minecraft:not_an_item"));
        assert!(registries.contains("minecraft:entity_type", "zombie"));
        assert!(!registries.contains("minecraft:entity_type", "zombi"));
        assert!(registries.contains("minecraft:mob_effect", "minecraft:speed"));
        assert!(registries.contains("minecraft:particle_type", "flame"));
        assert_eq!(registries.source.game_version, GAME_VERSION);
    }
}

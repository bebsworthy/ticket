//! TCK-bwvx: two real git clones of one project, in one [`World`]:
//!
//! ```ignore
//! let mut c = TwoClones::builder().titles(&["First", "Second"]).build();
//! move_with(&mut c.a, &c.ids[0], TicketStatus::Doing)?;
//! commit_all(&c.a_path, "a: move");
//! assert!(!pull(&c.b_path));
//! ```
//!
//! A (`<world>/a`) creates the titled tickets, runs the `seed` hook,
//! syncs and commits; B (`<world>/b`) clones, inits against its own
//! registry (one shortcode binds one path per registry) and adopts — the
//! builder asserts the adoption is conflict-free and byte-stable (`git
//! status --porcelain` empty). Each clone then has the other as
//! `origin`.

use std::path::PathBuf;

use ticket::project::registry::Registry;
use ticket::project::resolution::ResolvedProject;
use ticket::sync::sync_with;

use super::git::{commit_all, git};
use super::sandbox::{init_project, new_ticket, resolve_at};
use super::world::World;

type SeedHook<'s> = Box<dyn FnOnce(&mut ResolvedProject, &[String]) + 's>;

/// [`TwoClones::builder`]'s options.
pub struct TwoClonesBuilder<'s> {
    titles: Vec<String>,
    attributes: bool,
    seed: Option<SeedHook<'s>>,
}

impl<'s> TwoClonesBuilder<'s> {
    /// The tickets A creates (todo), in order; their ids are
    /// [`TwoClones::ids`].
    pub fn titles(mut self, titles: &[&str]) -> Self {
        self.titles = titles.iter().map(|title| title.to_string()).collect();
        self
    }

    /// `false` drops the init-written `.gitattributes` on both clones (a
    /// pre-TCK-0130 repository: no union merges). Default `true`.
    pub fn attributes(mut self, attributes: bool) -> Self {
        self.attributes = attributes;
        self
    }

    /// Runs on A after the tickets exist, before the seed sync + commit.
    pub fn seed(mut self, seed: impl FnOnce(&mut ResolvedProject, &[String]) + 's) -> Self {
        self.seed = Some(Box::new(seed));
        self
    }

    pub fn build(self) -> TwoClones {
        let world = World::new();
        let a_path = world.dir("a");
        let b_path = world.root().join("b");

        git(&a_path, &["init", "-q", "-b", "main"]);
        std::fs::write(a_path.join(".gitignore"), "/.ticket/\n").expect(".gitignore");
        init_project(&world, &mut world.registry(), "TCK", &a_path, None);
        let attrs = std::fs::read_to_string(a_path.join(".gitattributes")).expect("init wrote it");
        for rule in [
            "docs/tasks/**/history.log merge=union",
            "docs/tasks/**/discussion.jsonl merge=union",
            "docs/tasks/**/assets.jsonl merge=union",
            "docs/tasks/**/assets/** -merge",
            "docs/tasks/_purged.log merge=union",
            "docs/tasks/_docs/comments.jsonl merge=union",
        ] {
            assert!(attrs.contains(rule), "{rule} missing: {attrs}");
        }
        if !self.attributes {
            std::fs::remove_file(a_path.join(".gitattributes")).expect("drop attributes");
        }
        let mut a = resolve_at(&world.registry_path(), &a_path);
        let ids: Vec<String> = self
            .titles
            .iter()
            .map(|title| new_ticket(&mut a, title))
            .collect();
        if let Some(seed) = self.seed {
            seed(&mut a, &ids);
        }
        // TCK-0132: the first sync writes the theme registry mirror.
        let out = sync_with(&a, false, false, false).expect("seed sync");
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        commit_all(&a_path, "seed");

        git(
            world.root(),
            &[
                "clone",
                "-q",
                a_path.to_str().expect("utf8 path"),
                b_path.to_str().expect("utf8 path"),
            ],
        );
        git(&b_path, &["checkout", "-q", "-B", "main"]);
        let b_registry = world.dir("registry-b").join("projects.toml");
        init_project(
            &world,
            &mut Registry::at(&b_registry).expect("b registry"),
            "TCK",
            &b_path,
            None,
        );
        if !self.attributes {
            // B's init re-creates it; keep the attribute-less world.
            std::fs::remove_file(b_path.join(".gitattributes")).expect("drop attributes");
        }
        let b = resolve_at(&b_registry, &b_path);
        let out = sync_with(&b, false, false, false).expect("adopt");
        assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        assert_eq!(
            out.data["adoptions"].as_array().expect("adoptions").len(),
            ids.len(),
            "{}",
            out.markdown
        );
        assert_eq!(
            git(&b_path, &["status", "--porcelain"]),
            "",
            "adoption is byte-stable: {}",
            out.markdown
        );
        git(
            &a_path,
            &[
                "remote",
                "add",
                "origin",
                b_path.to_str().expect("utf8 path"),
            ],
        );
        TwoClones {
            world,
            a_path,
            b_path,
            a,
            b,
            ids,
        }
    }
}

/// Two adopted clones (see the module docs).
pub struct TwoClones {
    pub world: World,
    pub a_path: PathBuf,
    pub b_path: PathBuf,
    pub a: ResolvedProject,
    pub b: ResolvedProject,
    /// A's tickets, in [`TwoClonesBuilder::titles`] order.
    pub ids: Vec<String>,
}

impl TwoClones {
    pub fn builder<'s>() -> TwoClonesBuilder<'s> {
        TwoClonesBuilder {
            titles: Vec::new(),
            attributes: true,
            seed: None,
        }
    }
}

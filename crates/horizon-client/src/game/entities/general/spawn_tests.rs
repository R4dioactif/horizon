//! horizon-rust/horizon#18407: a mod spawns a declared general entity from code
//! (`LevelRef::spawn_general_entity`), as a mod's `new Entity(type, level)`, `setPos` and
//! `Level.addFreshEntity` add one. The fixture mod declares a saved and an unsaved type, ticks
//! the saved one through its part, hears every join, and can spawn from inside a part's tick
//! or keep a join out.
use super::*;
use crate::game::native_entity_refs::tests::with_game;
use horizon_client::chunk::Chunk;
use mod_api::{
    EntityJoinLevelEvent, EntityPart, EntityRef, Flow, GeneralEntityCategory,
    GeneralEntityTickEvent, GeneralSavePolicy, Hooks, LevelRef, Registrar, ServerHost, WorldEpoch,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// The payload version the fixture declares its types at: a fresh row carries it.
const VERSION: u16 = 7;

/// What the fixture heard, in order.
#[derive(Clone, Default)]
struct Heard {
    /// Each `general_entity_tick`, by row id.
    ticks: Arc<Mutex<Vec<u32>>>,
    /// Each `entity_join_level`: id, kind and whether it came with a chunk.
    joins: Arc<Mutex<Vec<(u32, String, bool)>>>,
    /// Armed by a test: the next hull tick spawns one more hull from inside it.
    spawn_in_tick: Arc<AtomicBool>,
    /// What that spawn answered.
    spawned_in_tick: Arc<Mutex<Option<Option<EntityRef>>>>,
    /// Armed by a test: every join of a hull is kept out.
    refuse_joins: Arc<AtomicBool>,
}

/// The hull's behaviour: counts its ticks and, when armed, spawns another hull from its own tick
/// through the handle a mod calls.
struct Hull(Heard);

#[mod_api::horizon_part]
impl EntityPart for Hull {
    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        self.0.ticks.lock().unwrap().push(event.entity.id());
        if self.0.spawn_in_tick.swap(false, Relaxed) {
            let level = host.level("minecraft:overworld").unwrap();
            let child = level.spawn_general_entity(host, "mymod:hull", [2.5, 64.0, 0.5], b"child");
            *self.0.spawned_in_tick.lock().unwrap() = Some(child);
        }
    }
}

struct Declare(Heard);

#[mod_api::__subscriptions]
impl Hooks for Declare {
    fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
        for (path, save) in [
            ("hull", GeneralSavePolicy::Save),
            ("spark", GeneralSavePolicy::NoSave),
        ] {
            r.declare_general_entity(
                path,
                GeneralEntityCategory::Misc,
                1.0,
                1.0,
                save,
                true,
                8,
                3,
                VERSION,
                &[],
            )
            .unwrap();
        }
        r.entity_part("mymod:hull", Hull(self.0.clone()));
    }
    fn entity_join_level(
        &self,
        _: &mut dyn ServerHost,
        event: &mut EntityJoinLevelEvent<'_>,
    ) -> Flow {
        self.0.joins.lock().unwrap().push((
            event.entity,
            event.kind.into(),
            event.loaded_from_disk,
        ));
        if self.0.refuse_joins.load(Relaxed) && event.kind == "mymod:hull" {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

/// A server game with the fixture mod loaded and chunk (0, 0) in place; the registration phase
/// is scoped around it as `tick_tests.rs`' fixture scopes its own.
fn with_hulls(test: impl FnOnce(&mut Game<'_>, LevelRef, Heard)) {
    let heard = Heard::default();
    let declare = Declare(heard.clone());
    mod_platform::__private::initialize().expect("test registration requires the mod API runtime");
    let _phase = mod_api::__private::PhaseOwner::scope(mod_api::__private::ModPhase::Registration);
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new("mymod", Box::new(declare))].into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            game.options.dedicated = Some(Vec::new());
            game.native_level_opened(crate::game::Dim::Overworld);
            game.build_registries();
            game.reset_entity_residency();
            game.world
                .chunks
                .insert((0, 0), std::sync::Arc::new(Chunk::empty(0, 0)));
            let _world = mod_api::__private::PhaseOwner::scope(mod_api::__private::ModPhase::World);
            let level = game.level(game.dim.id()).unwrap();
            test(game, level, heard)
        })
    });
}

/// One entity phase, as `tick_tests.rs` drives it.
fn tick(game: &mut Game<'_>) {
    game.tickets.update(None);
    game.begin_ordered_ticks();
    game.tick_general().unwrap();
}

/// The fresh entity is a row of its declared type where it was asked for, with the payload at
/// the declared version, a new UUID, no motion and no rotation (`Entity.<init>`); it joins once
/// as a fresh add and ticks through its part from the next entity pass.
#[test]
#[ignore = "daily"]
fn a_spawned_general_entity_joins_and_ticks_with_its_payload() {
    with_hulls(|game, level, heard| {
        let hull = game
            .level_spawn_general_entity(level, "mymod:hull", [0.5, 64.0, 0.25], b"blocks")
            .expect("a declared type in a loaded chunk spawns");
        let rows = &game.resident_entities.general.rows;
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, hull.id());
        assert_eq!(general_type_catalog().key(row.type_slot), "mymod:hull");
        assert_eq!(row.position, Vec3::new(0.5, 64.0, 0.25));
        assert_eq!(row.velocity, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(row.rotation, [0.0, 0.0]);
        assert_eq!(row.payload_bytes, b"blocks");
        assert_eq!(row.payload_version, VERSION);
        assert_ne!(row.uuid, [0; 4]);
        assert_eq!(
            *heard.joins.lock().unwrap(),
            [(hull.id(), "mymod:hull".to_owned(), false)]
        );
        // The handle resolves the row it names.
        assert_eq!(game.entity_position(hull), Some([0.5, 64.0, 0.25]));
        tick(game);
        tick(game);
        assert_eq!(*heard.ticks.lock().unwrap(), [hull.id(), hull.id()]);
        // A second spawn is its own entity.
        let other = game
            .level_spawn_general_entity(level, "mymod:hull", [1.5, 64.0, 0.5], &[])
            .unwrap();
        assert_ne!(other.id(), hull.id());
        let rows = &game.resident_entities.general.rows;
        assert_ne!(rows[0].uuid, rows[1].uuid);
        assert!(rows[1].payload_bytes.is_empty());
    });
}

/// A part's own tick spawns through the handle: the call runs inside the row's transaction, so
/// the handle comes back at once and the join is told at the root commit; the new row does not
/// tick in the pass that made it and ticks from the next.
#[test]
#[ignore = "daily"]
fn a_part_tick_spawns_a_general_entity_that_ticks_from_the_next_pass() {
    with_hulls(|game, level, heard| {
        let parent = game
            .level_spawn_general_entity(level, "mymod:hull", [0.5, 64.0, 0.5], b"parent")
            .unwrap();
        heard.spawn_in_tick.store(true, Relaxed);
        tick(game);
        let child = heard
            .spawned_in_tick
            .lock()
            .unwrap()
            .take()
            .expect("the armed tick ran")
            .expect("the spawn from the part's tick returns a handle");
        assert_eq!(*heard.ticks.lock().unwrap(), [parent.id()]);
        let row = game
            .resident_entities
            .general
            .rows
            .iter()
            .find(|row| row.id == child.id())
            .expect("the child is a row after the commit");
        assert_eq!(row.payload_bytes, b"child");
        assert_eq!(
            heard.joins.lock().unwrap().last(),
            Some(&(child.id(), "mymod:hull".to_owned(), false))
        );
        tick(game);
        assert_eq!(
            *heard.ticks.lock().unwrap(),
            [parent.id(), parent.id(), child.id()]
        );
    });
}

/// A `Save` type's spawned row saves with its chunk, payload and version included, and loads
/// back as itself; a `NoSave` type's spawned row writes no record.
#[test]
#[ignore = "daily"]
fn a_spawned_general_entity_saves_and_loads_by_its_save_policy() {
    with_hulls(|game, level, heard| {
        let hull = game
            .level_spawn_general_entity(level, "mymod:hull", [0.5, 64.0, 0.5], b"mass=40")
            .unwrap();
        game.level_spawn_general_entity(level, "mymod:spark", [1.5, 64.0, 0.5], b"spark")
            .unwrap();
        assert_eq!(game.resident_entities.general.rows.len(), 2);
        let uuid = game.resident_entities.general.rows[0].uuid;
        let mut chunks = game.entity_chunks(&HashSet::from([(0, 0)]), true);
        let (_, records) = chunks.remove(0);
        let ours: Vec<&Tag> = records
            .iter()
            .filter(|tag| {
                matches!(tag.get("id"), Some(Tag::String(id)) if id.to_string_lossy().starts_with("mymod:"))
            })
            .collect();
        assert_eq!(ours.len(), 1, "only the saved type writes a record");
        let saved = ours[0].clone();
        let record = record_from_compound(&saved).unwrap();
        assert_eq!(record.envelope.type_key, "mymod:hull");
        assert_eq!(record.envelope.payload_bytes, b"mass=40");
        assert_eq!(record.envelope.payload_version, VERSION);
        assert_eq!(record.uuid, uuid);
        assert!(game.resident_entities.general.rows.is_empty());
        heard.joins.lock().unwrap().clear();
        game.load_listed("mymod:hull", None, None, saved).unwrap();
        let rows = &game.resident_entities.general.rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].uuid, uuid);
        assert_eq!(rows[0].payload_bytes, b"mass=40");
        assert_ne!(rows[0].id, hull.id(), "a reload is a new incarnation");
    });
}

/// Every refusal spawns nothing and tells no mod: a kind no mod declared as a general entity
/// (a vanilla kind and a mob among them), a payload one byte over the bound, a position that
/// isn't finite, out of bounds or in an unloaded chunk, and a stale level. The bound itself is
/// accepted.
#[test]
#[ignore = "daily"]
fn a_general_spawn_refuses_undeclared_kinds_and_bad_input() {
    with_hulls(|game, level, heard| {
        let at = [0.5, 64.0, 0.5];
        let stale = LevelRef::new(WorldEpoch::new(0), game.dim.key());
        let over = vec![0u8; limits::PAYLOAD_LIMIT + 1];
        let refused: [(&str, LevelRef, &str, [f64; 3], &[u8]); 9] = [
            ("undeclared", level, "mymod:missing", at, &[]),
            ("vanilla", level, "minecraft:item_display", at, &[]),
            ("mob", level, "minecraft:cow", at, &[]),
            ("payload over", level, "mymod:hull", at, &over),
            ("nan", level, "mymod:hull", [f64::NAN, 64.0, 0.5], &[]),
            ("bounds", level, "mymod:hull", [0.5, 20_000_000.0, 0.5], &[]),
            (
                "bounds",
                level,
                "mymod:hull",
                [f64::from(i32::MAX), 64.0, 0.5],
                &[],
            ),
            ("unloaded", level, "mymod:hull", [1000.5, 64.0, 0.5], &[]),
            ("stale", stale, "mymod:hull", at, &[]),
        ];
        let next = game.next_entity;
        for (why, level, kind, pos, payload) in refused {
            assert_eq!(
                game.level_spawn_general_entity(level, kind, pos, payload),
                None,
                "{why}"
            );
        }
        assert!(game.resident_entities.general.rows.is_empty());
        assert_eq!(game.mobs.len(), 0);
        assert!(heard.joins.lock().unwrap().is_empty());
        assert_eq!(game.next_entity, next, "a refusal takes no id");
        let at_bound = vec![0u8; limits::PAYLOAD_LIMIT];
        assert!(
            game.level_spawn_general_entity(level, "mymod:hull", at, &at_bound)
                .is_some()
        );
    });
}

/// A mod that keeps the join out leaves nothing behind, and the call answers None.
#[test]
#[ignore = "daily"]
fn a_general_spawn_a_mod_keeps_out_answers_none() {
    with_hulls(|game, level, heard| {
        heard.refuse_joins.store(true, Relaxed);
        assert_eq!(
            game.level_spawn_general_entity(level, "mymod:hull", [0.5, 64.0, 0.5], &[]),
            None
        );
        assert!(game.resident_entities.general.rows.is_empty());
        assert_eq!(heard.joins.lock().unwrap().len(), 1);
    });
}

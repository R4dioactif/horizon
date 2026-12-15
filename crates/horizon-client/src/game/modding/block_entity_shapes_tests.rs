#![cfg(test)]
//! `BlockEntityRef::set_shapes`: a `shapes_from_block_entity` block's outline and collision,
//! published by its block entity, and every reader that takes them.
use crate::game::native_entity_refs::tests::{run_fresh_cases, with_game_at};
use horizon_client::chunk::Chunk;
use horizon_client::collisions::{SceneCollisions, no_collision_empty};
use horizon_client::containers::{BlockEntity, ModBlockEntity};
use horizon_core::geometry::{Aabb, Vec3};
use mod_api::{
    BlockEntityShapes, BlockEntityShapesError as E, Hooks, HostTransaction, ModEntry, Mods,
    Registrar, ServerHost,
};
use std::sync::Arc;

const PANEL: &str = "shape_test:panel";
/// Owned by the same block entity type, without the flag.
const PLAIN: &str = "shape_test:plain";

struct Fixture;
#[mod_api::__subscriptions]
impl Hooks for Fixture {
    fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
        r.block_entity_type("panel").blocks(&[PANEL, PLAIN]).build();
    }
    fn blocks(&self, _: &mod_api::RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        let mut panel = mod_api::Block::new(PANEL, "minecraft:stone");
        panel.shapes_from_block_entity = true;
        event.blocks.push(panel);
        event
            .blocks
            .push(mod_api::Block::new(PLAIN, "minecraft:stone"));
    }
}

/// A slab of `height` sixteenths, as both lists.
fn slab(height: f64) -> BlockEntityShapes {
    let b = [0.0, 0.0, 0.0, 1.0, height / 16.0, 1.0];
    BlockEntityShapes::new(vec![b], vec![b])
}

fn publish(
    host: &mut dyn ServerHost,
    entity: mod_api::BlockEntityRef,
    shapes: Option<BlockEntityShapes>,
) -> Result<bool, E> {
    let mut out = None;
    host.transaction(|host, _| {
        out = Some(entity.set_shapes(host, shapes));
        Ok::<_, ()>(())
    })
    .unwrap();
    out.unwrap()
}

#[test]
#[ignore = "daily"]
fn a_published_shape_is_what_collision_the_outline_and_the_push_out_read() {
    const NAME: &str = "game::block_entity_shapes_tests::a_published_shape_is_what_collision_the_outline_and_the_push_out_read";
    if run_fresh_cases(NAME, "HORIZON_BLOCK_ENTITY_SHAPES_CHILD", &["shapes"]) {
        return;
    }
    let mods: Mods = vec![ModEntry::new("shape_test", Box::new(Fixture))].into();
    crate::game::api_values::install_parts(&mods).unwrap();
    mod_platform::testing::with_mods(mods, || {
        mod_api::__private::mark_game_thread();
        let base = std::path::PathBuf::from(std::env::var_os("HORIZON_TEST_RESOURCES").unwrap());
        let root = crate::game::mods::content_root(&base, &Default::default())
            .unwrap()
            .prepared()
            .to_path_buf();
        with_game_at(root, |game| {
            game.options.dedicated = Some(Vec::new());
            game.world
                .chunks
                .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
            let registry = &game.pack.assets.registry;
            let (panel, plain) = (
                registry.default_state(PANEL).unwrap(),
                registry.default_state(PLAIN).unwrap(),
            );
            // Half published at x 1; a panel that never publishes at x 3; the unflagged block at x 5.
            let (half, unpublished, unflagged) = ((1, 64, 1), (3, 64, 1), (5, 64, 1));
            for ((x, y, z), state) in [(half, panel), (unpublished, panel), (unflagged, plain)] {
                game.world.set(x, y, z, state).unwrap();
                game.world.block_entities.insert(
                    (x, y, z),
                    BlockEntity::Mod(Box::new(ModBlockEntity::new(
                        "shape_test:panel".into(),
                        Default::default(),
                    ))),
                );
            }
            let level = game.level("minecraft:overworld").unwrap();
            let handle = |game: &mut crate::game::Game<'_>, (x, y, z): (i32, i32, i32)| {
                game.block_entity(level, [x, y, z]).unwrap()
            };

            // The checks: refused by name, never clamped, nothing stored.
            let entity = handle(game, half);
            let too_many = BlockEntityShapes::new(vec![[0.0; 6]; 65], vec![]);
            assert_eq!(
                publish(game, entity, Some(too_many)),
                Err(E::TooManyBoxes {
                    collision: false,
                    count: 65,
                    limit: 64
                })
            );
            let nan = BlockEntityShapes::new(vec![], vec![[0.0, f64::NAN, 0.0, 1.0, 1.0, 1.0]]);
            assert_eq!(
                publish(game, entity, Some(nan)),
                Err(E::NotFinite {
                    collision: true,
                    index: 0
                })
            );
            let inverted = BlockEntityShapes::new(vec![], vec![[0.0, 0.6, 0.0, 1.0, 0.5, 1.0]]);
            assert_eq!(
                publish(game, entity, Some(inverted)),
                Err(E::InvertedBox {
                    collision: true,
                    index: 0
                })
            );
            let other = handle(game, unflagged);
            assert_eq!(publish(game, other, Some(slab(8.0))), Err(E::NotDeclared));

            // Published, then the same again: nothing changed.
            assert_eq!(publish(game, entity, Some(slab(8.0))), Ok(true));
            assert_eq!(publish(game, entity, Some(slab(8.0))), Ok(false));

            let free = |game: &crate::game::Game<'_>, (x, y, z): (i32, i32, i32), low: f64| {
                let mut scene = SceneCollisions {
                    world: &game.world,
                    binding: game.res.collision(),
                    subject: None,
                };
                let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
                no_collision_empty(
                    &mut scene,
                    Aabb::new(
                        Vec3::new(x + 0.25, y + low, z + 0.25),
                        Vec3::new(x + 0.75, y + low + 0.2, z + 0.75),
                    ),
                )
            };
            assert!(!free(game, half, 0.1), "below 8/16 the half panel collides");
            assert!(
                free(game, half, 0.6),
                "above 8/16 it is open: what it published"
            );
            assert!(
                !free(game, unpublished, 0.6),
                "unpublished: its declared full cube"
            );

            // The outline the crosshair picks and the selection box draws.
            let top = |game: &crate::game::Game<'_>, (x, y, z): (i32, i32, i32)| {
                game.outline_boxes([x, y, z])
                    .iter()
                    .map(|b| b[4])
                    .fold(f64::MIN, f64::max)
            };
            assert_eq!(top(game, half), 64.5, "the published outline");
            assert_eq!(top(game, unpublished), 65.0, "the declared outline");

            // Standing on the half panel is not standing in a wall (`moveTowardsClosestSpace`).
            let nudge = |game: &crate::game::Game<'_>, x: f64| {
                let body =
                    horizon_client::motion::PlayerMotion::new(game.motion, Vec3::new(x, 64.5, 1.5))
                        .unwrap();
                crate::game::closest_space_nudge(&body, &game.world, game.res.facts())
            };
            assert_eq!(nudge(game, 1.5), [None, None], "on the half panel, no push");
            assert_ne!(
                nudge(game, 3.5),
                [None, None],
                "in the unpublished panel, pushed out"
            );

            // Saved with the block entity and read back from the save.
            let BlockEntity::Mod(saved) = &game.world.block_entities.get(&half).unwrap() else {
                unreachable!()
            };
            let tag = horizon_client::save::block_entity_encode::encode(
                half,
                &BlockEntity::Mod(saved.clone()),
                PANEL,
            );
            let (_, loaded) = horizon_client::save::decode_block_entity(&tag).unwrap();
            let BlockEntity::Mod(loaded) = loaded else {
                unreachable!()
            };
            assert_eq!(loaded.shapes(), saved.shapes(), "saved and loaded");
            assert!(
                !loaded
                    .nbt
                    .contains_key(&horizon_client::containers::SHAPES_KEY.into()),
                "beside the mod's data, never in it"
            );

            // An aborted publish puts the old shapes back.
            game.transaction(|host, _| {
                assert_eq!(entity.set_shapes(host, Some(slab(2.0))), Ok(true));
                Err::<(), ()>(())
            })
            .unwrap_err();
            assert_eq!(top(game, half), 64.5, "the abort kept 8/16");

            // A box past the cell is found one block out, as vanilla's scan finds a fence's.
            let tall = BlockEntityShapes::new(vec![], vec![[0.0, 0.0, 0.0, 1.0, 1.5, 1.0]]);
            assert_eq!(publish(game, entity, Some(tall)), Ok(true));
            assert!(
                !free(game, (1, 65, 1), 0.2),
                "the box reaching into the cell above"
            );
            assert!(free(game, (1, 65, 1), 0.6), "and no higher");

            // A clear goes back to the declared shapes.
            assert_eq!(publish(game, entity, None), Ok(true));
            assert!(
                !free(game, half, 0.6),
                "cleared: the declared full cube again"
            );
            assert_eq!(publish(game, entity, None), Ok(false));

            // A removed block entity's handle is stale.
            game.world.block_entities.remove(&half);
            assert_eq!(publish(game, entity, Some(slab(8.0))), Err(E::Stale));
        });
    });
}

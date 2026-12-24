//! `LevelChunk.setBlockState` drops the old block's entity with all that belongs to it: the next
//! block entity there starts with none of it.
use horizon_client::containers::{BlockEntity, ModBlockEntity};
use horizon_core::nbt::Tag;
use std::sync::Arc;

#[test]
#[ignore = "daily"]
fn a_command_leaves_nothing_of_a_replaced_mod_block_entity() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        for (x, command) in [
            (2, "setblock 2 200 4 barrel"),
            (4, "setblock 4 200 4 barrel strict"),
            (6, "fill 6 200 4 6 200 4 barrel"),
        ] {
            let key = (x, 200, 4);
            assert!(game.run_command(&format!("setblock {x} 200 4 stone")));
            let kept = Tag::compound([
                ("lock", Tag::compound([("count", Tag::Int(1))])),
                ("components", Tag::compound([("a:b", Tag::Int(1))])),
            ]);
            let entity = ModBlockEntity::new("a:cupboard".into(), Default::default());
            game.world
                .block_entities
                .insert(key, BlockEntity::Mod(Box::new(entity)));
            game.world.set_block_entity_metadata(key, &kept);
            game.world
                .set_block_name(key, Some(Tag::String("Cupboard".into())));
            assert!(game.world.block_lock(key).is_some());
            assert!(game.run_command(command));
            assert!(matches!(
                game.world.block_entities.get(&key),
                Some(BlockEntity::Chest(_))
            ));
            assert_eq!(game.world.block_lock(key), None, "{command}: lock");
            assert_eq!(game.world.block_name(key), None, "{command}: name");
            assert!(
                game.world.block_entity_extras(key).source.is_none(),
                "{command}: components"
            );
        }
    });
}

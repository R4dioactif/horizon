//! `Block.dropResources` hands the block entity to the loot table whoever
//! breaks the block: a player, a command, a piston.
use super::*;
use horizon_core::nbt::Tag;
use horizon_core::position::ChunkPos;
use std::sync::Arc;

const TABLE: &str = r#"{"type":"minecraft:block","pools":[{"rolls":1,"entries":[{
    "type":"minecraft:item","name":"minecraft:barrel","modifier":{
        "type":"minecraft:copy_components","source":"block_entity",
        "include":["minecraft:custom_data"]}}]}]}"#;

#[test]
#[ignore = "daily"]
fn a_level_break_copies_the_block_entity_as_a_player_break_does() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        game.world_root =
            std::env::temp_dir().join(format!("horizon-level-break-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&game.world_root);
        let pack = game.world_root.join("datapacks/copies");
        let tables = pack.join("data/minecraft/loot_table/blocks");
        std::fs::create_dir_all(&tables).unwrap();
        std::fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack":{"description":"copies"}}"#,
        )
        .unwrap();
        std::fs::write(tables.join("barrel.json"), TABLE).unwrap();
        std::fs::write(
            game.world_root.join("datapacks.json"),
            r#"{"enabled":["vanilla","file/copies"],"disabled":[]}"#,
        )
        .unwrap();
        let stack = game.reload_datapacks(false, &[]).unwrap();
        game.world_tables = game
            .stage_world_tables(&stack, false, &game.options.resources.clone())
            .unwrap()
            .0;
        game.ensure_datapacks();
        let barrel = |kept: &str| {
            format!("barrel{{components:{{\"minecraft:custom_data\":{{kept:{kept}}}}}}}")
        };
        assert!(game.run_command(&format!("setblock 4 200 4 {}", barrel("1"))));
        assert!(game.run_command("setblock 4 200 4 air destroy"));
        assert!(game.run_command(&format!("setblock 8 200 4 {}", barrel("2"))));
        let pos = BlockPos::new(8, 200, 4);
        let state = game.world.block(8, 200, 4);
        let asked = game.with_level(|_, level, _| level.block_drops_of(pos, state, None, None));
        let kept = |stack: &ItemStack| {
            let saved = horizon_client::save::item_to_nbt(stack);
            let data = saved.get("components")?.get("minecraft:custom_data")?;
            data.get("kept").cloned()
        };
        let dropped: Vec<_> = game.dropped.iter().map(|d| kept(&d.stack)).collect();
        assert_eq!(dropped, [Some(Tag::Int(1))], "/setblock destroy");
        let asked: Vec<_> = asked.iter().map(kept).collect();
        assert_eq!(asked, [Some(Tag::Int(2))], "Block.getDrops");
        std::fs::remove_dir_all(&game.world_root).unwrap();
    });
}

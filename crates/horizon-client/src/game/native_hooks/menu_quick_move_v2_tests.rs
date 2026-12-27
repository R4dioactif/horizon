#![cfg(test)]
//! `BlockEntityPart::menu_quick_move_v2`: a mod that takes a whole shift-clicked stack empties its
//! slot, for a guest and for the world's owner, and no click makes or loses an item.
use crate::game::Game;
use horizon_client::{
    containers::{BlockEntity, ModBlockEntity, ModBlockEntityFields},
    items::ItemStack,
    menu::Input,
};
use horizon_protocol::packets::play;
use mod_api::{
    BlockEntityPart, BlockPart, Flow, Hooks, MenuQuickMoveEvent, MenuQuickMoveV2Event, ModEntry,
    Registrar, RegistrationContext, ServerHost,
};
use std::sync::Arc;

const BLOCK: &str = "quick_probe:bin";
const MENU: &str = "minecraft:generic_9x1";
const POS: (i32, i32, i32) = (3, 64, 4);

/// Iron goes whole to the block's last slot, or from another block slot to the sixth; 32 clay is
/// taken; dirt is moved but the click not taken, so the older hook takes all but one of it.
struct Bin;
#[mod_api::horizon_part]
impl BlockPart for Bin {}
#[mod_api::horizon_part]
impl BlockEntityPart for Bin {
    fn screen(
        &self,
        _: &dyn mod_api::Host,
        _: &mut mod_api::ScreenEvent<'_>,
    ) -> Option<mod_api::Screen> {
        Some(mod_api::Screen {
            slots: (0..9).map(|i| Some([18.0 * i as f32, 18.0])).collect(),
            ..Default::default()
        })
    }
    fn menu_quick_move_v2(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MenuQuickMoveV2Event<'_>,
    ) -> Flow {
        let held = event.stack.as_ref().unwrap();
        match held.item().id(host).as_str() {
            "minecraft:iron_ingot" => {
                let to = if event.slot < event.container_slots {
                    5
                } else {
                    8
                };
                event.entity.items[to] = event.stack.take();
                Flow::Cancel
            }
            "minecraft:clay_ball" => {
                let split = event.stack.take().unwrap().split(32);
                event.entity.items[0] = split.taken;
                *event.stack = split.remainder;
                Flow::Cancel
            }
            "minecraft:dirt" => {
                event.entity.items[1] = event.stack.take();
                Flow::Continue
            }
            _ => Flow::Continue,
        }
    }
    fn menu_quick_move(
        &self,
        host: &mut dyn ServerHost,
        event: &mut MenuQuickMoveEvent<'_>,
    ) -> Flow {
        match event.stack.item().id(host).as_str() {
            "minecraft:dirt" => {
                let split = event.stack.clone().split(event.stack.count() - 1);
                assert_eq!(event.entity.items[1], None, "an untaken move is undone");
                event.entity.items[2] = split.taken;
                event.stack.set_count(1).unwrap();
                Flow::Cancel
            }
            "minecraft:gold_ingot" => Flow::Continue,
            taken => panic!("{taken} was taken before"),
        }
    }
}

struct Probe;
#[mod_api::__subscriptions]
impl Hooks for Probe {
    fn blocks(&self, _: &RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        event
            .blocks
            .push(mod_api::Block::new(BLOCK, "minecraft:stone"));
    }
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let block = r.block_key(BLOCK);
        r.block_container(
            &block,
            mod_api::ModContainer {
                slots: 9,
                menu: Some(MENU.into()),
                ..Default::default()
            },
        );
        let kind = r.block_entity_type("bin").blocks(&[BLOCK]).build();
        r.block_entity_part(&kind, Bin).unwrap();
    }
}

type Slots = Vec<Option<ItemStack>>;

/// The filled slots of the block and of the clicking player's inventory, as (slot, item, count).
type Filled = Vec<(usize, String, u32)>;
fn filled(slots: &[Option<ItemStack>]) -> Filled {
    (slots.iter().enumerate())
        .filter_map(|(i, s)| s.as_ref().map(|s| (i, s.item.to_string(), s.count)))
        .collect()
}

fn block(game: &Game<'_>) -> Slots {
    let Some(BlockEntity::Mod(entity)) = game.world.block_entities.get(&POS) else {
        panic!("the block keeps its entity");
    };
    entity.items.clone()
}

fn set_block(game: &mut Game<'_>, slot: Option<(usize, &ItemStack)>) {
    let mut items = vec![None; 9];
    if let Some((slot, stack)) = slot {
        items[slot] = Some(stack.clone());
    }
    let fields = ModBlockEntityFields {
        items,
        ..Default::default()
    };
    let entity = ModBlockEntity::new("quick_probe:bin".into(), fields);
    game.world
        .block_entities
        .insert(POS, BlockEntity::Mod(Box::new(entity)));
}

/// Where a stack is shift-clicked: an inventory slot, or a slot of the block.
#[derive(Clone, Copy, Debug)]
enum From {
    Inventory(usize),
    Block(usize),
}

/// Shift-clicks a stack in the open menu and gives every filled slot after it: the block's, then
/// the inventory's.
fn shift_click(
    game: &mut Game<'_>,
    guest: Option<u32>,
    from: From,
    stack: &ItemStack,
) -> (Filled, Filled) {
    let mut inventory: Slots = vec![None; 36];
    if let From::Inventory(i) = from {
        inventory[i] = Some(stack.clone());
    }
    let in_block = match from {
        From::Block(slot) => Some((slot, stack)),
        From::Inventory(_) => None,
    };
    let pos = [POS.0, POS.1, POS.2];
    let after = if let Some(conn) = guest {
        set_block(game, in_block);
        let hub = &mut game.lan.as_mut().unwrap().hub;
        hub.update_guest(conn, |guest| {
            guest.inventory = inventory.clone();
        })
        .unwrap();
        assert!(game.lan_open_container(conn, POS));
        let guest = game.lan.as_ref().unwrap().hub.guest(conn).unwrap();
        let menu = guest.menu.as_ref().unwrap();
        let slot = match from {
            From::Block(slot) => slot,
            From::Inventory(i @ 0..9) => 9 + 27 + i,
            From::Inventory(i) => i,
        };
        let click = play::ContainerClick {
            container: menu.window,
            state: menu.state,
            slot: slot as i16,
            button: 0,
            input: 1,
            changed: Vec::new(),
            carried: None,
        };
        game.lan_guest_packet(conn, play::Serverbound::ContainerClick(click));
        let guest = game.lan.as_ref().unwrap().hub.guest(conn).unwrap();
        let after = guest.inventory.to_vec();
        game.guest_close_all(conn);
        after
    } else {
        set_block(game, in_block);
        game.inventory = inventory;
        game.open_block_effect_menu(pos);
        // The block's slots are the ones its screen shows.
        game.open_native_screen(POS, Some(POS), 1, MENU, None)
            .unwrap();
        assert!(game.native_screen_shown());
        let slot = match from {
            From::Block(slot) => 300 + slot,
            From::Inventory(i) => i,
        };
        let took = game.click_open_inventory(Some(slot), 0, Input::QuickMove);
        assert!(took, "{stack:?} at {from:?}");
        let after = game.inventory.to_vec();
        game.close_container();
        after
    };
    (filled(&block(game)), filled(&after))
}

#[test]
#[ignore = "daily"]
fn a_shift_click_a_mod_takes_whole_empties_the_slot() {
    if crate::game::native_entity_refs::tests::run_fresh_cases(
        "game::native_hooks::menu_quick_move_v2_tests::a_shift_click_a_mod_takes_whole_empties_the_slot",
        "HORIZON_MENU_QUICK_MOVE_CHILD",
        &["clicks"],
    ) {
        return;
    }
    let mods: mod_api::Mods = vec![ModEntry::new("quick_probe", Box::new(Probe))].into();
    mod_platform::__private::install(mods.clone());
    crate::game::api_values::install_parts(&mods).unwrap();
    mod_api::__private::mark_game_thread();
    let base = std::path::PathBuf::from(std::env::var_os("HORIZON_TEST_RESOURCES").unwrap());
    let root = crate::game::mods::content_root(&base, &Default::default()).unwrap();
    crate::game::native_guest_turn_tests::with_guests_at(root.prepared().to_owned(), |game| {
        let chunk = horizon_client::chunk::Chunk::empty(0, 0);
        game.world.chunks.insert((0, 0), Arc::new(chunk));
        let containers = game.native_containers();
        game.world.block_entities.set_mod_containers(containers);
        let state = game.pack.assets.registry.default_state(BLOCK).unwrap();
        game.world.set(POS.0, POS.1, POS.2, state).unwrap();

        // (where, item, count, the block's filled slots after, the inventory's)
        type Left = &'static [(usize, u32)];
        let cases: [(From, &str, u32, Left, Left); 6] = [
            (From::Inventory(0), "iron_ingot", 64, &[(8, 64)], &[]),
            (From::Inventory(20), "iron_ingot", 1, &[(8, 1)], &[]),
            (From::Block(3), "iron_ingot", 7, &[(5, 7)], &[]),
            (From::Inventory(4), "clay_ball", 40, &[(0, 32)], &[(4, 8)]),
            // The newer hook lets the click be, so the older one is asked as before.
            (From::Inventory(5), "dirt", 10, &[(2, 9)], &[(5, 1)]),
            // Neither takes it: the game's own routing.
            (From::Inventory(6), "gold_ingot", 5, &[(0, 5)], &[]),
        ];
        for guest in [Some(12), None] {
            for (from, item, count, in_block, in_inventory) in cases {
                if guest.is_none() && item == "gold_ingot" {
                    continue; // The screen, not this click, routes the owner's.
                }
                let id = format!("minecraft:{item}");
                let named = |slots: Left| -> Filled {
                    slots.iter().map(|&(i, n)| (i, id.clone(), n)).collect()
                };
                let after = shift_click(game, guest, from, &ItemStack::new(&id, count));
                assert_eq!(
                    after,
                    (named(in_block), named(in_inventory)),
                    "{count} {item} at {from:?}, guest {guest:?}: (block, inventory)"
                );
            }
        }
    });
}

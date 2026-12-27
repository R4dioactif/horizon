//! The `menu_quick_move_v2` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A player shift-clicked slot `slot` of the menu of the mod block
    /// entity at `pos`: `menu_quick_move` with a `stack` that can end up
    /// empty. `stack` starts as a copy of what the slot holds; take what you
    /// move out of it (all of it with `event.stack.take()`), put that in
    /// `entity.items` or in another block through its `ITEMS` capability, and
    /// return `Flow::Cancel`: the slot then holds what is left in `stack`,
    /// nothing for `None` (whatever you wrote to that slot of
    /// `entity.items`), the game's routing is skipped, and the player's
    /// client gets the menu again. With `Flow::Continue` `entity.items` goes
    /// back to what it held, the slot keeps its stack, and `menu_quick_move`
    /// is asked next, then the game moves the stack as for any container. A
    /// click taken here never reaches `menu_quick_move`.
    ///
    /// `slot`, `container_slots`, when it is asked, and the player and
    /// `entity` during the call are as for `menu_quick_move`.
    #[hook(
        side = "server",
        contract = "cancel",
        out = "handled",
        scope = "block_entity",
        key = "entity",
        version = 2,
        neoforge = "none (a Java menu overrides AbstractContainerMenu.quickMoveStack; no event)",
        cancellable = true
    )]
    fn menu_quick_move_v2();
}

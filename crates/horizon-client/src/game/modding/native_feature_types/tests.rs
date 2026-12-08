use super::*;
use crate::game::api_values::install_parts;
use horizon_world::registry::BlockStateId;
use mod_api::{Hooks, ModEntry, Registrar, RegistrationContext};

/// `{"type": "test:pillar", "height": h}`: a column of `block`, h high, standing on the
/// heightmap's surface at the origin, written only where the world has air.
struct Pillar {
    block: BlockKey,
}
struct Placed {
    block: BlockKey,
    height: i32,
}
impl FeatureType for Pillar {
    fn decode(&self, json: &str) -> Result<Arc<dyn Feature>, String> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let height = value["height"]
            .as_i64()
            .ok_or("a pillar needs its height")?;
        Ok(Arc::new(Placed {
            block: self.block,
            height: height as i32,
        }))
    }
}
impl Feature for Placed {
    fn place(&self, context: &mut dyn FeaturePlaceContext) -> bool {
        let [x, _, z] = context.origin();
        let Some(ground) = context.height(HeightmapType::WorldSurfaceWg, x, z) else {
            return false;
        };
        let state = context.state(self.block);
        // One draw, so the random the engine lends reaches the mod.
        let lean = context.random().next_int_bound(2);
        let mut placed = false;
        for dy in 0..self.height {
            let pos = [x + lean, ground + dy, z];
            if context.block(pos).is_some_and(|s| context.is_air(s)) {
                placed |= context.set_block(pos, state);
            }
        }
        placed
    }
}

/// The engine's side of placement: air everywhere except a stone at (1, 65, 0), a surface at 64,
/// and every write recorded.
struct World {
    air: BlockStateId,
    stone: BlockStateId,
    writes: Vec<([i32; 3], BlockStateId)>,
}
impl ModFeatureWorld for World {
    fn block(&mut self, position: [i32; 3]) -> Option<BlockStateId> {
        Some(if position == [1, 65, 0] {
            self.stone
        } else {
            self.air
        })
    }
    fn set_block(&mut self, position: [i32; 3], state: BlockStateId) -> bool {
        self.writes.push((position, state));
        true
    }
    fn height(
        &mut self,
        _: horizon_world::heightmap::HeightmapType,
        _: i32,
        _: i32,
    ) -> Option<i32> {
        Some(64)
    }
    fn seed(&mut self) -> i64 {
        0
    }
    fn sea_level(&mut self) -> i32 {
        63
    }
    fn min_y(&mut self) -> i32 {
        -64
    }
    fn max_y(&mut self) -> i32 {
        319
    }
}

/// A random that always draws `next`.
struct Fixed(i32);
impl ModFeatureRandom for Fixed {
    fn next_int_bound(&mut self, _: i32) -> i32 {
        self.0
    }
    fn next_long(&mut self) -> i64 {
        0
    }
    fn next_float(&mut self) -> f32 {
        0.0
    }
    fn next_double(&mut self) -> f64 {
        0.0
    }
    fn next_boolean(&mut self) -> bool {
        false
    }
}

/// Air and stone, resolved for the mods as the game resolves a world's blocks.
fn registry() -> &'static BlockRegistry {
    let facts = serde_json::json!({
        "states": [
            ["air", true, false, "", {"id":"minecraft:air","properties":{}}],
            ["stone", false, false, "", {"id":"minecraft:stone","properties":{}}]
        ],
        "defaults":{"minecraft:air":0,"minecraft:stone":1}
    });
    let registry: &'static BlockRegistry = Box::leak(Box::new(
        BlockRegistry::from_facts_json(facts.to_string().as_bytes()).unwrap(),
    ));
    crate::game::api_values::resolve_block_definitions(registry).unwrap();
    registry
}

/// The engine reads the mod's own decoder under its namespaced id; the decoded feature places
/// the mod's block where the mod said, in the engine's state ids, through the engine's world and
/// random, and a decoder's refusal comes back as its message.
#[test]
fn a_registered_feature_type_decodes_and_places_through_the_engine_world() {
    struct Registers;
    #[mod_api::__subscriptions]
    impl Hooks for Registers {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            let block = r.block_key("minecraft:stone");
            r.register_feature_type("pillar", Pillar { block });
        }
    }
    install_parts(&[ModEntry::new("test", Box::new(Registers))]).unwrap();
    let registry = registry();
    let types = installed_feature_types();
    let pillar = types["test:pillar"]
        .decode(r#"{"type":"test:pillar","height":3}"#, registry)
        .unwrap();
    let (air, stone) = (
        registry.default_state("minecraft:air").unwrap(),
        registry.default_state("minecraft:stone").unwrap(),
    );
    let mut world = World {
        air,
        stone,
        writes: Vec::new(),
    };
    assert!(pillar.place(&mut world, &mut Fixed(1), [0, 70, 0]));
    // Leaning by the draw (x + 1), from the surface up; (1, 65, 0) is stone already.
    assert_eq!(world.writes, [([1, 64, 0], stone), ([1, 66, 0], stone)]);
    let refused = types["test:pillar"].decode(r#"{"type":"test:pillar"}"#, registry);
    assert_eq!(refused.err().as_deref(), Some("a pillar needs its height"));
}

/// `{"type": "breaker:boulder"}`: its `place` panics, saying which mod call the thread was in.
struct Breaks;
struct Broken;
impl FeatureType for Breaks {
    fn decode(&self, _: &str) -> Result<Arc<dyn Feature>, String> {
        Ok(Arc::new(Broken))
    }
}
impl Feature for Broken {
    fn place(&self, _: &mut dyn FeaturePlaceContext) -> bool {
        let call = mod_api::content::crash::current_native_call().expect("inside a mod call");
        panic!(
            "{} {} {}",
            call.id,
            call.hook,
            call.part.unwrap_or_default()
        )
    }
}

/// A panic in the mod's `place` is not caught: it leaves the adapter as a panic, for the game's
/// crash path, while the thread is marked as inside that mod's call of that type. The mark ends
/// with the call.
#[test]
fn a_panic_in_a_mod_feature_propagates_naming_the_mod_and_type() {
    drop(mod_platform::content::crash::enter_native_mod(
        mod_api::content::crash::ModCall {
            id: "test",
            hook: "setup",
            part: None,
        },
    ));
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    let registry = registry();
    let breaks = TypeAdapter {
        owner: Owner {
            mod_id: "breaker",
            id: "breaker:boulder",
        },
        feature_type: Arc::new(Breaks),
    };
    let broken = breaks.decode("{}", registry).unwrap();
    let air = registry.default_state("minecraft:air").unwrap();
    let mut world = World {
        air,
        stone: air,
        writes: Vec::new(),
    };
    let placed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        broken.place(&mut world, &mut Fixed(0), [0, 0, 0])
    }));
    let payload = placed.expect_err("place panics");
    assert_eq!(
        payload.downcast_ref::<String>().map(String::as_str),
        Some("breaker place breaker:boulder")
    );
    assert!(mod_api::content::crash::current_native_call().is_none());
}

/// Each type a mod may not register is refused at startup, naming the mod.
#[test]
fn invalid_feature_types_refuse_registration() {
    struct Invalid;
    #[mod_api::__subscriptions]
    impl Hooks for Invalid {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            let block = r.block_key("minecraft:stone");
            r.register_feature_type("pillar", Pillar { block });
            r.register_feature_type("pillar", Pillar { block });
            r.register_feature_type("other:pillar", Pillar { block });
            r.register_feature_type("Pillar", Pillar { block });
        }
    }
    let errors = install_parts(&[ModEntry::new("test", Box::new(Invalid))]).unwrap_err();
    let expected = [
        "test registered feature type test:pillar twice",
        "test declares \"other:pillar\" in unowned namespace \"other\"",
        "test declares invalid identifier \"test:Pillar\"",
    ];
    assert_eq!(errors.len(), expected.len(), "{errors:?}");
    for (error, expected) in errors.iter().zip(expected) {
        assert!(error.contains(expected), "{error}");
    }
}

/// A wasm mod's registrar has only the operations that cross to wasm; its registration of a
/// feature type stops loading, naming the type.
#[test]
#[should_panic(expected = "feature type \"boulder\": a wasm mod cannot register a feature type")]
fn a_wasm_mods_feature_type_is_refused_by_name() {
    struct Guest;
    impl mod_api::DimensionsRegistrar for Guest {
        fn add_dimension(&mut self, _: &str, _: mod_api::DimensionSettings) {}
    }
    struct Nothing;
    impl FeatureType for Nothing {
        fn decode(&self, _: &str) -> Result<Arc<dyn Feature>, String> {
            Err(String::new())
        }
    }
    mod_api::DimensionsRegistrar::add_feature_type(&mut Guest, "boulder", Arc::new(Nothing));
}

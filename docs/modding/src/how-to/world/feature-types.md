# Feature types

Register a `FeatureType` in `Hooks::register` to place features your code draws: ores in your own
shape, boulders, rock layers. A data pack feature (`data/<ns>/worldgen/feature/<name>.json`, 26.3's
name for `configured_feature`) whose `"type"` is `"mymod:boulder"` then decodes and places by your
registered `mymod:boulder`. It is Java's `Feature` subclass with its codec, registered in
`FEATURE_TYPE`.

```rust,ignore
use mod_api::{
    BlockKey, Feature, FeaturePlaceContext, FeatureType, HeightmapType, Hooks, Registrar,
    RegistrationContext,
};
use std::sync::Arc;

/// `{"type": "mymod:boulder", "radius": 2}`
struct Boulder {
    stone: BlockKey,
}
struct PlacedBoulder {
    stone: BlockKey,
    radius: i32,
}
impl FeatureType for Boulder {
    fn decode(&self, json: &str) -> Result<Arc<dyn Feature>, String> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let radius = value["radius"].as_i64().ok_or("a boulder needs its radius")? as i32;
        Ok(Arc::new(PlacedBoulder { stone: self.stone, radius }))
    }
}
impl Feature for PlacedBoulder {
    fn place(&self, context: &mut dyn FeaturePlaceContext) -> bool {
        let [x, _, z] = context.origin();
        let Some(ground) = context.height(HeightmapType::WorldSurfaceWg, x, z) else {
            return false;
        };
        let stone = context.state(self.stone);
        let r = self.radius + context.random().next_int_bound(2);
        for (dx, dy, dz) in (-r..=r)
            .flat_map(|dx| (-r..=r).flat_map(move |dy| (-r..=r).map(move |dz| (dx, dy, dz))))
        {
            if dx * dx + dy * dy + dz * dz <= r * r {
                context.set_block([x + dx, ground + dy, z + dz], stone);
            }
        }
        true
    }
}

#[derive(Default)]
struct MyMod;
#[mod_api::horizon_mod]
impl Hooks for MyMod {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let stone = registrar.block_key("minecraft:mossy_cobblestone");
        registrar.register_feature_type("boulder", Boulder { stone });
    }
}
```

A placed feature (`data/<ns>/worldgen/placed_feature/`) names the feature as it names a vanilla
one, and a biome's step, a biome modifier's `add_features`, a selector such as
`minecraft:random_selector` or `/place feature` reach it the same way. The placed feature's
modifiers, the biome's steps and the feature seed stay the game's own.

Use an ID in your mod's namespace. A duplicate ID, an ID in another mod's namespace, an empty name
or a name with characters an ID can't hold stops startup with a message naming your mod. A feature
whose `"type"` no mod registered, or whose `decode` answers `Err`, places nothing, and the log names
it with the message.

## Decoding

`FeatureType::decode(&self, json: &str)` gets the whole JSON object, its `type` included, each time
worldgen data loads. Read your config there and keep what you need in the `Feature` you return:
block keys you resolved with `registrar.block_key` at registration, sizes, chances.

## Placing

World generation has no `Host`. Features place while chunks decorate, on worker threads, many at
once: your `FeatureType` and `Feature` must be `Send + Sync`, keep no mutable state, and give the
same blocks for the same seed, origin and draws. A panic is not caught: it takes the game's crash
path, and the report names your mod and the type.

`Feature::place(&self, context: &mut dyn FeaturePlaceContext) -> bool` answers whether it placed,
as Java's `Feature.place` does.

| `FeaturePlaceContext` method | Purpose |
|---|---|
| `origin` | The position the placed feature's modifiers chose |
| `random` | The placed feature's `StructureRandom`, seeded as vanilla seeds the feature |
| `seed`, `sea_level`, `min_y`, `max_y` | The world's seed and the level's bounds |
| `block`, `height` | Read a block or a heightmap height |
| `set_block` | `Feature.setBlock`: write a `BlockState`; a position decoration may not write is skipped and answers `false` |
| `state`, `is_air`, `metadata` | Build a `BlockState` from a `BlockKey`, test it, borrow the block metadata (`BlockState::with`, `property`) |

Writes reach the chunks being decorated: the centre chunk and the ring around it, as Java's
`WorldGenRegion`. A read or write that fails ends your feature: the rest of its reads answer
`None`, its writes `false`, and the game counts the feature as failed for that chunk, as it does a
vanilla feature.

Feature types are native only: a WebAssembly mod's `register_feature_type` stops loading with a
message naming the type, but its data pack can name a type a native mod registered. Block
entities, entities and post-processing marks are not reachable from a mod feature yet.

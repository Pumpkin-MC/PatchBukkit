use std::collections::HashMap;

use crate::{
    java::native_callbacks::{
        CALLBACK_CONTEXT,
        itemstack::proto_item_to_wit,
        sound::{resolve_sound, resolve_sound_category},
    },
    proto::patchbukkit::{
        common::{EmptyRequest, Uuid as ProtoUuid},
        world::{
            ChunkCoordProto, CreateWorldExplosionRequest, EntitySummaryProto, GetBiomeRequest,
            GetBiomeResponse, GetBlockDataRequest, GetBlockDataResponse, GetBlockEntityNbtRequest,
            GetBlockEntityNbtResponse, GetForceLoadedChunksRequest, GetForceLoadedChunksResponse,
            GetHighestBlockYRequest, GetHighestBlockYResponse, GetLightLevelRequest,
            GetLightLevelResponse, GetWorldBorderRequest, GetWorldEntitiesRequest,
            GetWorldEntitiesResponse, GetWorldGamerulesRequest, GetWorldGamerulesResponse,
            GetWorldInfoRequest, GetWorldInfoResponse, GetWorldsResponse, PlayWorldSoundRequest,
            SaveWorldRequest, SetBlockDataRequest, SetBlockEntityNbtRequest,
            SetChunkForceLoadedRequest, SetWorldBorderRequest, SetWorldDifficultyRequest,
            SetWorldGameruleRequest, SetWorldPvpRequest, SetWorldSpawnRequest, SetWorldTimeRequest,
            SetWorldWeatherRequest, SpawnParticleRequest, SpawnWorldEntityRequest,
            SpawnWorldEntityResponse, StrikeLightningRequest, WorldBorderData,
        },
    },
    wit::{
        ALL_GAME_RULE, WitBlockFlags, WitBlockPos, WitEntityType, WitExplosionInteraction,
        WitGameRule, WitGameRuleValue, WitHeightmapType, WitParticle, WitWorld, WitWorldDifficulty,
        WitWorldSpawnLocation, biome_to_name, entity_type_from_name, entity_type_to_name,
        format_block_state, from_wit_uuid, game_rule_from_name, parse_block_state_id,
        particle_from_name, to_wit_uuid,
    },
};

pub(crate) fn find_world(world_uuid_proto: Option<&ProtoUuid>) -> Option<WitWorld> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let target = world_uuid_proto.and_then(|p| uuid::Uuid::parse_str(&p.value).ok());
    let mut fallback = None;
    for world in ctx.server.get_all_worlds() {
        if let Some(target_uuid) = target
            && from_wit_uuid(world.get_uuid()) == target_uuid
        {
            return Some(world);
        }
        if fallback.is_none() {
            fallback = Some(world);
        }
    }
    fallback
}

pub(crate) fn find_world_exact(world_uuid: uuid::Uuid) -> Option<WitWorld> {
    let ctx = CALLBACK_CONTEXT.get()?;
    ctx.server
        .get_all_worlds()
        .into_iter()
        .find(|w| from_wit_uuid(w.get_uuid()) == world_uuid)
}

fn ensure_chunk_loaded(world: &WitWorld, x: i32, z: i32) {
    let chunk_x = x.div_euclid(16);
    let chunk_z = z.div_euclid(16);
    if !world.is_chunk_loaded(chunk_x, chunk_z) {
        let _ = world.get_chunk_at_async(chunk_x, chunk_z);
    }
}

const LEGACY_GAMERULE_ALIASES: &[(&str, WitGameRule, bool)] = &[
    ("doDaylightCycle", WitGameRule::AdvanceTime, false),
    ("doWeatherCycle", WitGameRule::AdvanceWeather, false),
    ("doTileDrops", WitGameRule::BlockDrops, false),
    ("doEntityDrops", WitGameRule::EntityDrops, false),
    ("doMobLoot", WitGameRule::MobDrops, false),
    ("doMobSpawning", WitGameRule::SpawnMobs, false),
    ("doPatrolSpawning", WitGameRule::SpawnPatrols, false),
    (
        "doTraderSpawning",
        WitGameRule::SpawnWanderingTraders,
        false,
    ),
    ("doInsomnia", WitGameRule::SpawnPhantoms, false),
    ("doWardenSpawning", WitGameRule::SpawnWardens, false),
    ("doImmediateRespawn", WitGameRule::ImmediateRespawn, false),
    ("doLimitedCrafting", WitGameRule::LimitedCrafting, false),
    (
        "doFireTick",
        WitGameRule::FireSpreadRadiusAroundPlayer,
        false,
    ),
    ("doVinesSpread", WitGameRule::SpreadVines, false),
    (
        "naturalRegeneration",
        WitGameRule::NaturalHealthRegeneration,
        false,
    ),
    (
        "announceAdvancements",
        WitGameRule::ShowAdvancementMessages,
        false,
    ),
    ("spawnRadius", WitGameRule::RespawnRadius, false),
    (
        "disableElytraMovementCheck",
        WitGameRule::ElytraMovementCheck,
        true,
    ),
    (
        "disablePlayerMovementCheck",
        WitGameRule::PlayerMovementCheck,
        true,
    ),
    ("disableRaids", WitGameRule::Raids, true),
    (
        "maxCommandChainLength",
        WitGameRule::MaxCommandSequenceLength,
        false,
    ),
    ("maxCommandForkCount", WitGameRule::MaxCommandForks, false),
    (
        "commandModificationBlockLimit",
        WitGameRule::MaxBlockModifications,
        false,
    ),
    ("minecartMaxSpeed", WitGameRule::MaxMinecartSpeed, false),
    (
        "snowAccumulationHeight",
        WitGameRule::MaxSnowAccumulationHeight,
        false,
    ),
];

fn snake_to_camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    let mut upper_next = false;
    for ch in snake.chars() {
        if ch == '_' {
            upper_next = true;
        } else if upper_next {
            out.push(ch.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn format_gamerule_value(val: WitGameRuleValue) -> String {
    match val {
        WitGameRuleValue::Bool(b) => b.to_string(),
        WitGameRuleValue::Int(i) => i.to_string(),
    }
}

/// Resolves a modern snake_case (`minecraft:keep_inventory`, `keep_inventory`) or
/// legacy Bukkit camelCase (`keepInventory`, `doDaylightCycle`) gamerule name into
/// a WIT `GameRule` and whether boolean polarity is inverted relative to the legacy name.
fn resolve_gamerule(name: &str) -> Option<(WitGameRule, bool)> {
    let stripped = name.strip_prefix("minecraft:").unwrap_or(name);

    // 1. Exact snake_case match
    if let Some(rule) = game_rule_from_name(stripped) {
        return Some((rule, false));
    }

    // 2. Legacy Bukkit / pre-1.21.11 camelCase aliases
    for &(alias, rule, inverted) in LEGACY_GAMERULE_ALIASES {
        if alias == stripped {
            return Some((rule, inverted));
        }
    }

    // 3. Generic camelCase -> snake_case conversion fallback
    let mut snake = String::with_capacity(stripped.len() + 6);
    for (idx, ch) in stripped.chars().enumerate() {
        if ch.is_uppercase() {
            if idx > 0 {
                snake.push('_');
            }
            snake.push(ch.to_ascii_lowercase());
        } else {
            snake.push(ch.to_ascii_lowercase());
        }
    }
    game_rule_from_name(&snake).map(|rule| (rule, false))
}

fn resolve_entity_type(name: &str) -> Option<WitEntityType> {
    if let Some(et) = entity_type_from_name(name) {
        return Some(et);
    }
    let clean = name
        .strip_prefix("minecraft:")
        .unwrap_or(name)
        .to_ascii_lowercase();
    match clean.as_str() {
        "lightning" => Some(WitEntityType::LightningBolt),
        "dropped_item" => Some(WitEntityType::Item),
        "primed_tnt" => Some(WitEntityType::Tnt),
        "mushroom_cow" => Some(WitEntityType::Mooshroom),
        "snowman" => Some(WitEntityType::SnowGolem),
        "ender_crystal" => Some(WitEntityType::EndCrystal),
        "firework" => Some(WitEntityType::FireworkRocket),
        "fishing_hook" => Some(WitEntityType::FishingBobber),
        "thrown_exp_bottle" => Some(WitEntityType::ExperienceBottle),
        "leash_hitch" => Some(WitEntityType::LeashKnot),
        "minecart_chest" => Some(WitEntityType::ChestMinecart),
        "minecart_furnace" => Some(WitEntityType::FurnaceMinecart),
        "minecart_hopper" => Some(WitEntityType::HopperMinecart),
        "minecart_tnt" => Some(WitEntityType::TntMinecart),
        "minecart_command" => Some(WitEntityType::CommandBlockMinecart),
        "minecart_mob_spawner" => Some(WitEntityType::SpawnerMinecart),
        _ => None,
    }
}

pub fn ffi_native_bridge_get_block_data_impl(
    request: GetBlockDataRequest,
) -> Option<GetBlockDataResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    let state = world.get_block_state(WitBlockPos {
        x: request.x,
        y: request.y,
        z: request.z,
    });
    Some(GetBlockDataResponse {
        block_state: format_block_state(&state),
    })
}

pub fn ffi_native_bridge_set_block_data_impl(request: SetBlockDataRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let state_id = parse_block_state_id(&request.block_state);
    let flags = if request.apply_physics {
        WitBlockFlags::NOTIFY_NEIGHBORS | WitBlockFlags::NOTIFY_LISTENERS
    } else {
        WitBlockFlags::NOTIFY_LISTENERS
    };
    ensure_chunk_loaded(&world, request.x, request.z);
    world.set_block_state(
        WitBlockPos {
            x: request.x,
            y: request.y,
            z: request.z,
        },
        state_id,
        flags,
    );
    Some(())
}

pub fn ffi_native_bridge_spawn_particle_impl(request: SpawnParticleRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let particle = particle_from_name(&request.particle).unwrap_or(WitParticle::Flame);
    let pos = (request.x, request.y, request.z);
    let offset = (request.offset_x, request.offset_y, request.offset_z);
    let max_speed = request.extra as f32;
    let count = request.count;
    let force = request.force;

    let maybe_uuid = request
        .world_uuid
        .as_ref()
        .and_then(|u| uuid::Uuid::parse_str(&u.value).ok());
    if let Some(uuid) = maybe_uuid
        && let Some(player) = ctx.server.get_player_by_uuid(to_wit_uuid(uuid))
    {
        player.spawn_particle_raw(
            particle,
            force,
            pos,
            offset,
            max_speed,
            count,
            &request.data,
        );
        return Some(());
    }

    if let Some(world) = find_world(request.world_uuid.as_ref()) {
        world.spawn_particle_raw(
            particle,
            force,
            pos,
            offset,
            max_speed,
            count,
            &request.data,
        );
    }

    Some(())
}

pub fn ffi_native_bridge_get_worlds_impl(_request: EmptyRequest) -> Option<GetWorldsResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let world_uuids = ctx
        .server
        .get_all_worlds()
        .into_iter()
        .map(|w| ProtoUuid {
            value: from_wit_uuid(w.get_uuid()).to_string(),
        })
        .collect();

    Some(GetWorldsResponse { world_uuids })
}

pub fn ffi_native_bridge_get_world_border_impl(
    request: GetWorldBorderRequest,
) -> Option<WorldBorderData> {
    let world = find_world(request.world_uuid.as_ref())?;
    let wb = world.get_world_border();

    Some(WorldBorderData {
        center_x: wb.get_center_x(),
        center_z: wb.get_center_z(),
        size: wb.get_diameter(),
        target_size: wb.get_target_diameter(),
        speed: wb.get_target_speed(),
        warning_time: wb.get_warning_delay(),
        warning_blocks: wb.get_warning_distance(),
        damage_per_block: wb.get_damage_amount(),
        damage_buffer: wb.get_damage_buffer(),
        max_center_coordinate: wb.get_max_center_coordinate(),
    })
}

pub fn ffi_native_bridge_set_world_border_impl(request: SetWorldBorderRequest) -> Option<()> {
    let border_data = request.border?;
    let world = find_world(request.world_uuid.as_ref())?;
    let wb = world.get_world_border();

    wb.set_center(border_data.center_x, border_data.center_z);
    let diameter = if border_data.target_size > 0.0 {
        border_data.target_size
    } else {
        border_data.size
    };
    let speed = (border_data.speed > 0).then_some(border_data.speed as u64);
    if diameter > 0.0 {
        wb.set_diameter(diameter, speed);
    }
    wb.set_warning_delay(border_data.warning_time);
    wb.set_warning_distance(border_data.warning_blocks);
    wb.set_damage_amount(border_data.damage_per_block);
    wb.set_damage_buffer(border_data.damage_buffer);
    if border_data.max_center_coordinate > 0 {
        wb.set_max_center_coordinate(border_data.max_center_coordinate);
    }

    Some(())
}

pub fn ffi_native_bridge_get_world_info_impl(
    request: GetWorldInfoRequest,
) -> Option<GetWorldInfoResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let world = find_world(request.world_uuid.as_ref())?;

    let min_height = world.get_min_y();
    let height = world.get_height() as i32;
    let max_height = world.get_max_y();
    let logical_height = world.get_logical_height() as i32;
    let sea_level = world.get_sea_level();
    let dimension = world.get_dimension();
    let name = world.get_id();
    let seed = world.get_seed();
    let difficulty = match world.get_difficulty() {
        WitWorldDifficulty::Peaceful => "Peaceful",
        WitWorldDifficulty::Easy => "Easy",
        WitWorldDifficulty::Normal => "Normal",
        WitWorldDifficulty::Hard => "Hard",
    }
    .to_string();
    let hardcore = ctx.server.is_hardcore();
    let spawn = world.get_spawn_location();
    let time = world.get_time_of_day() as i64;
    let full_time = world.get_world_age();
    let is_storm = world.is_raining();
    let is_thundering = world.is_thundering();
    let weather_duration = world.get_weather_duration();
    let thunder_duration = world.get_thunder_duration();
    let clear_weather_duration = world.get_clear_weather_duration();

    let pvp = match world.get_game_rule(WitGameRule::Pvp) {
        WitGameRuleValue::Bool(val) => val,
        WitGameRuleValue::Int(val) => val != 0,
    };

    Some(GetWorldInfoResponse {
        min_height,
        max_height,
        height,
        seed,
        name,
        dimension,
        sea_level,
        logical_height,
        difficulty,
        hardcore,
        pvp,
        spawn_x: spawn.pos.x,
        spawn_y: spawn.pos.y,
        spawn_z: spawn.pos.z,
        spawn_angle: spawn.yaw,
        time,
        full_time,
        is_storm,
        is_thundering,
        weather_duration,
        thunder_duration,
        clear_weather_duration,
    })
}

pub fn ffi_native_bridge_set_world_time_impl(request: SetWorldTimeRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    if request.time >= 0 {
        world.set_time_of_day(request.time as u64);
    }
    if request.full_time >= 0 {
        world.set_world_age(request.full_time);
    }
    Some(())
}

pub fn ffi_native_bridge_set_world_weather_impl(request: SetWorldWeatherRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    if request.clear_weather_duration > 0 {
        world.set_clear_weather_duration(request.clear_weather_duration);
    }
    if request.weather_duration > 0 {
        world.set_weather_duration(request.weather_duration);
    }
    world.set_raining(request.storm);
    world.set_thundering(request.thundering);
    if request.thunder_duration > 0 {
        world.set_thunder_duration(request.thunder_duration);
    }
    Some(())
}

pub fn ffi_native_bridge_set_world_spawn_impl(request: SetWorldSpawnRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    world.set_spawn_location(WitWorldSpawnLocation {
        pos: WitBlockPos {
            x: request.x,
            y: request.y,
            z: request.z,
        },
        yaw: request.angle,
        pitch: 0.0,
    });
    Some(())
}

pub fn ffi_native_bridge_set_world_difficulty_impl(
    request: SetWorldDifficultyRequest,
) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let diff = match request.difficulty.to_uppercase().as_str() {
        "PEACEFUL" => WitWorldDifficulty::Peaceful,
        "EASY" => WitWorldDifficulty::Easy,
        "HARD" => WitWorldDifficulty::Hard,
        _ => WitWorldDifficulty::Normal,
    };
    world.set_difficulty(diff);
    Some(())
}

pub fn ffi_native_bridge_set_world_pvp_impl(request: SetWorldPvpRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    world.set_game_rule(WitGameRule::Pvp, WitGameRuleValue::Bool(request.pvp));
    Some(())
}

pub fn ffi_native_bridge_set_world_gamerule_impl(request: SetWorldGameruleRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let Some((rule, inverted)) = resolve_gamerule(&request.rule) else {
        return Some(());
    };
    let current = world.get_game_rule(rule);
    match current {
        WitGameRuleValue::Bool(_) => {
            if let Ok(mut b) = request.value.trim().to_ascii_lowercase().parse::<bool>() {
                if inverted {
                    b = !b;
                }
                world.set_game_rule(rule, WitGameRuleValue::Bool(b));
            }
        }
        WitGameRuleValue::Int(_) => {
            if let Ok(i) = request.value.trim().parse::<i32>() {
                world.set_game_rule(rule, WitGameRuleValue::Int(i));
            } else if request.rule == "doFireTick"
                && let Ok(b) = request.value.trim().to_ascii_lowercase().parse::<bool>()
            {
                world.set_game_rule(rule, WitGameRuleValue::Int(if b { 128 } else { 0 }));
            }
        }
    }
    Some(())
}

pub fn ffi_native_bridge_get_world_gamerules_impl(
    request: GetWorldGamerulesRequest,
) -> Option<GetWorldGamerulesResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    let mut gamerules =
        HashMap::with_capacity(ALL_GAME_RULE.len() * 2 + LEGACY_GAMERULE_ALIASES.len());
    for &(rule, key) in ALL_GAME_RULE {
        let val = format_gamerule_value(world.get_game_rule(rule));
        let camel = snake_to_camel(key);
        if camel != key {
            gamerules.entry(camel).or_insert_with(|| val.clone());
        }
        gamerules.insert(key.to_string(), val);
    }
    for &(alias, rule, inverted) in LEGACY_GAMERULE_ALIASES {
        let raw_val = world.get_game_rule(rule);
        let mapped = match raw_val {
            WitGameRuleValue::Bool(b) if inverted => (!b).to_string(),
            other => format_gamerule_value(other),
        };
        gamerules.insert(alias.to_string(), mapped);
    }
    Some(GetWorldGamerulesResponse { gamerules })
}

pub fn ffi_native_bridge_get_world_entities_impl(
    request: GetWorldEntitiesRequest,
) -> Option<GetWorldEntitiesResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let world = find_world(request.world_uuid.as_ref())?;
    let world_uuid = from_wit_uuid(world.get_uuid());

    let mut entities = Vec::new();
    for p in ctx.server.get_all_players() {
        if from_wit_uuid(p.get_world().get_uuid()) != world_uuid {
            continue;
        }
        let (x, y, z) = p.get_position();
        entities.push(EntitySummaryProto {
            uuid: Some(ProtoUuid {
                value: from_wit_uuid(p.get_id()).to_string(),
            }),
            entity_type: "player".to_string(),
            x,
            y,
            z,
            yaw: p.get_yaw(),
            pitch: p.get_pitch(),
            is_player: true,
            custom_name: p.get_name(),
            entity_id: p.as_entity().get_id() as i32,
        });
    }

    for e in world.get_entities() {
        let (x, y, z) = e.get_position();
        let custom_name = e
            .get_custom_name()
            .map(|c| c.get_text())
            .unwrap_or_default();
        entities.push(EntitySummaryProto {
            uuid: Some(ProtoUuid {
                value: from_wit_uuid(e.get_uuid()).to_string(),
            }),
            entity_type: entity_type_to_name(e.get_type()).to_string(),
            x,
            y,
            z,
            yaw: e.get_yaw(),
            pitch: e.get_pitch(),
            is_player: false,
            custom_name,
            entity_id: e.get_id() as i32,
        });
    }

    Some(GetWorldEntitiesResponse { entities })
}

pub fn ffi_native_bridge_spawn_world_entity_impl(
    request: SpawnWorldEntityRequest,
) -> Option<SpawnWorldEntityResponse> {
    let world = find_world(request.world_uuid.as_ref())?;

    let new_uuid = if let Some(ref u) = request.entity_uuid {
        uuid::Uuid::parse_str(&u.value).unwrap_or_else(|_| uuid::Uuid::new_v4())
    } else {
        uuid::Uuid::new_v4()
    };
    let wit_uuid = to_wit_uuid(new_uuid);
    let pos = (request.x, request.y, request.z);

    let Some(entity_type) = resolve_entity_type(&request.entity_type) else {
        return Some(SpawnWorldEntityResponse {
            entity_uuid: None,
            success: false,
            entity_id: -1,
        });
    };

    let Some(entity) = (if entity_type == WitEntityType::Item && request.item_stack.is_some() {
        if let Some(stack) = proto_item_to_wit(request.item_stack.as_ref()) {
            world.spawn_item_with_uuid(pos, stack, wit_uuid, request.yaw, request.pitch)
        } else {
            world.spawn_entity_with_uuid(entity_type, pos, wit_uuid, request.yaw, request.pitch)
        }
    } else if entity_type == WitEntityType::ExperienceOrb && request.experience > 0 {
        world.spawn_experience_orb_with_uuid(
            pos,
            request.experience as u32,
            wit_uuid,
            request.yaw,
            request.pitch,
        )
    } else {
        world.spawn_entity_with_uuid(entity_type, pos, wit_uuid, request.yaw, request.pitch)
    }) else {
        return Some(SpawnWorldEntityResponse {
            entity_uuid: None,
            success: false,
            entity_id: -1,
        });
    };

    let entity_id = entity.get_id() as i32;
    Some(SpawnWorldEntityResponse {
        entity_uuid: Some(ProtoUuid {
            value: new_uuid.to_string(),
        }),
        success: true,
        entity_id,
    })
}

pub fn ffi_native_bridge_create_world_explosion_impl(
    request: CreateWorldExplosionRequest,
) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let interaction = if request.break_blocks {
        WitExplosionInteraction::Block
    } else {
        WitExplosionInteraction::None
    };
    world.create_explosion(
        (request.x, request.y, request.z),
        request.power,
        request.set_fire,
        interaction,
    );
    Some(())
}

pub fn ffi_native_bridge_play_world_sound_impl(request: PlayWorldSoundRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let pos = (request.x, request.y, request.z);
    let category = resolve_sound_category(&request.category);
    if let Some(sound) = resolve_sound(&request.sound) {
        if request.seed != 0 {
            world.play_sound_with_seed(
                sound,
                category,
                pos,
                request.volume,
                request.pitch,
                request.seed,
            );
        } else {
            world.play_sound(sound, category, pos, request.volume, request.pitch);
        }
    } else if !request.sound.is_empty() {
        world.play_custom_sound(&request.sound, category, pos, request.volume, request.pitch);
    }
    Some(())
}

pub fn ffi_native_bridge_set_chunk_force_loaded_impl(
    request: SetChunkForceLoadedRequest,
) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    world.set_chunk_force_loaded(request.x, request.z, request.forced);
    Some(())
}

pub fn ffi_native_bridge_get_force_loaded_chunks_impl(
    request: GetForceLoadedChunksRequest,
) -> Option<GetForceLoadedChunksResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    let chunks = world
        .get_force_loaded_chunks()
        .into_iter()
        .map(|(x, z)| ChunkCoordProto { x, z })
        .collect();
    Some(GetForceLoadedChunksResponse { chunks })
}

pub fn ffi_native_bridge_save_world_impl(request: SaveWorldRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    let _ = world.save();
    Some(())
}

pub fn ffi_native_bridge_get_biome_impl(request: GetBiomeRequest) -> Option<GetBiomeResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    ensure_chunk_loaded(&world, request.x, request.z);
    let biome = world.get_biome(WitBlockPos {
        x: request.x,
        y: request.y,
        z: request.z,
    });
    Some(GetBiomeResponse {
        biome: format!("minecraft:{}", biome_to_name(biome)),
    })
}

pub fn ffi_native_bridge_get_highest_block_y_impl(
    request: GetHighestBlockYRequest,
) -> Option<GetHighestBlockYResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    ensure_chunk_loaded(&world, request.x, request.z);
    let y = match request.heightmap {
        1 => world.get_heightmap_height(WitHeightmapType::MotionBlocking, request.x, request.z),
        2 => world.get_heightmap_height(
            WitHeightmapType::MotionBlockingNoLeaves,
            request.x,
            request.z,
        ),
        _ => world.get_top_block_y(request.x, request.z),
    };
    Some(GetHighestBlockYResponse { y })
}

pub fn ffi_native_bridge_get_light_level_impl(
    request: GetLightLevelRequest,
) -> Option<GetLightLevelResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    ensure_chunk_loaded(&world, request.x, request.z);
    let pos = WitBlockPos {
        x: request.x,
        y: request.y,
        z: request.z,
    };
    let block_light = i32::from(world.get_block_light(pos));
    let sky_light = i32::from(world.get_sky_light(pos));
    Some(GetLightLevelResponse {
        block_light,
        sky_light,
    })
}

pub fn ffi_native_bridge_strike_lightning_impl(request: StrikeLightningRequest) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    world.strike_lightning((request.x, request.y, request.z), request.effect_only);
    Some(())
}

/// Converts unnamed root compound NBT (`[0x0A, entries..., 0x00]`) returned by WIT
/// into Java `NbtIo`-compatible named root compound NBT (`[0x0A, 0x00, 0x00, entries..., 0x00]`).
fn unnamed_nbt_to_named(bytes: &[u8]) -> Vec<u8> {
    if bytes.first() == Some(&0x0A) {
        let mut out = Vec::with_capacity(bytes.len() + 2);
        out.push(0x0A);
        out.push(0x00);
        out.push(0x00);
        out.extend_from_slice(&bytes[1..]);
        out
    } else {
        bytes.to_vec()
    }
}

/// Converts Java `NbtIo` named root compound NBT (`[0x0A, hi, lo, name..., entries..., 0x00]`)
/// into unnamed root compound NBT (`[0x0A, entries..., 0x00]`) expected by WIT.
fn named_nbt_to_unnamed(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() >= 3 && bytes[0] == 0x0A {
        let name_len = usize::from(u16::from_be_bytes([bytes[1], bytes[2]]));
        if bytes.len() >= 3 + name_len {
            let mut out = Vec::with_capacity(bytes.len() - 2 - name_len);
            out.push(0x0A);
            out.extend_from_slice(&bytes[3 + name_len..]);
            return out;
        }
    }
    bytes.to_vec()
}

pub fn ffi_native_bridge_get_block_entity_nbt_impl(
    request: GetBlockEntityNbtRequest,
) -> Option<GetBlockEntityNbtResponse> {
    let world = find_world(request.world_uuid.as_ref())?;
    ensure_chunk_loaded(&world, request.x, request.z);
    if let Some(bytes) = world.get_block_entity_nbt(WitBlockPos {
        x: request.x,
        y: request.y,
        z: request.z,
    }) {
        Some(GetBlockEntityNbtResponse {
            exists: true,
            nbt: unnamed_nbt_to_named(&bytes),
        })
    } else {
        Some(GetBlockEntityNbtResponse {
            exists: false,
            nbt: Vec::new(),
        })
    }
}

pub fn ffi_native_bridge_set_block_entity_nbt_impl(
    request: SetBlockEntityNbtRequest,
) -> Option<()> {
    let world = find_world(request.world_uuid.as_ref())?;
    ensure_chunk_loaded(&world, request.x, request.z);
    let pos = WitBlockPos {
        x: request.x,
        y: request.y,
        z: request.z,
    };

    if request.remove || request.nbt.is_empty() {
        world.remove_block_entity(pos);
        return Some(());
    }

    let unnamed = named_nbt_to_unnamed(&request.nbt);
    if let Err(e) = world.set_block_entity_nbt(pos, &unnamed) {
        tracing::warn!(
            "Failed to set block entity NBT at ({}, {}, {}): {e}",
            pos.x,
            pos.y,
            pos.z
        );
    }
    Some(())
}

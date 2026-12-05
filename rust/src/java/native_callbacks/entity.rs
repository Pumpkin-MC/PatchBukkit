use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::{
    java::native_callbacks::{
        CALLBACK_CONTEXT,
        utils::{NativeBridgeWriteGuard, with_player, with_player_uuid},
        world::find_world_exact,
    },
    proto::patchbukkit::{
        common::{Location, Uuid, Vec3, World as ProtoWorld},
        entity::{
            AddPotionEffectRequest, AttributeModifierProto, DamageEntityRequest,
            EntityHealthResponse, EntityInfoResponse, EntityMetadataResponse,
            EntityPassengersResponse, EntityVelocityResponse, GetCooldownRequest,
            GetCooldownResponse, GetEntityAttributeRequest, GetEntityAttributeResponse,
            GetEntityIdResponse, GetEntityInfoRequest, GetEntityUuidRequest, GetEntityUuidResponse,
            GetExperienceResponse, GetFoodLevelResponse, GetGamemodeResponse,
            GetPlayerLocaleResponse, GetPlayerPoseStateResponse, GetPlayerTimeWeatherResponse,
            GetPotionEffectsResponse, IsOnGroundResponse, IsOpResponse, KickPlayerRequest,
            ModifyEntityAttributeModifierRequest, ModifyEntityPassengerRequest,
            ModifyScoreboardTagRequest, PlayerConnectionInfoResponse, PlayerSleepRequest,
            PotionEffectProto, RemovePotionEffectRequest, SendActionBarRequest,
            SendBlockChangeRequest, SendGameEventRequest, SendPluginMessageRequest,
            SendRawPacketRequest, SendResourcePackRequest, SendTitleRequest,
            SetCompassTargetRequest, SetCooldownRequest, SetDisplayNameRequest,
            SetEntityAbsorptionRequest, SetEntityAttributeBaseRequest, SetEntityHealthRequest,
            SetEntityMetadataRequest, SetEntityPoseRequest, SetEntityVelocityRequest,
            SetExhaustionRequest, SetExperienceRequest, SetFoodLevelRequest, SetGamemodeRequest,
            SetOpRequest, SetPlayerListHeaderFooterRequest, SetPlayerListNameRequest,
            SetPlayerTimeRequest, SetPlayerWeatherRequest, SetRespawnPointRequest,
            SetSaturationRequest, SetSneakingRequest, SetSpectatorTargetRequest,
            SetSprintingRequest, StopSoundRequest, SwingHandRequest, TeleportEntityRequest,
            UpdateBossBarRequest,
        },
    },
    wit::{
        WitAttribute, WitAttributeModifier, WitBlockPos, WitClientGameEvent, WitEntity,
        WitEntityPose, WitHand, WitJavaKickOptions, WitJavaResourcePack, WitModifierOperation,
        WitPermissionLevel, WitPlayer, WitPlayerWeather, WitSocketTeardownPolicy,
        WitStatusEffectInstance, WitStatusEffectType, WitTextComponent, attribute_from_name,
        entity_type_to_name, from_wit_uuid, gamemode_from_i32, gamemode_to_i32,
        parse_block_state_id, perm_level_to_i32, sound_category_from_name, status_effect_from_name,
        status_effect_to_name, to_wit_uuid,
    },
};

type CompassTargets = HashMap<uuid::Uuid, (f64, f64, f64)>;

static PLAYER_COMPASS_TARGETS: LazyLock<Mutex<CompassTargets>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn find_entity(target_uuid: uuid::Uuid) -> Option<WitEntity> {
    if let Some(entity) = with_player_uuid(target_uuid, |p| p.as_entity()) {
        return Some(entity);
    }
    let ctx = CALLBACK_CONTEXT.get()?;
    let wit_uuid = to_wit_uuid(target_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid) {
            return Some(entity);
        }
    }
    None
}

fn resolve_status_effect(name: &str) -> Option<WitStatusEffectType> {
    if let Some(eff) = status_effect_from_name(name) {
        return Some(eff);
    }
    let clean = name
        .trim()
        .strip_prefix("minecraft:")
        .unwrap_or(name.trim())
        .to_ascii_lowercase();
    match clean.as_str() {
        "slow" => Some(WitStatusEffectType::Slowness),
        "fast_digging" => Some(WitStatusEffectType::Haste),
        "slow_digging" => Some(WitStatusEffectType::MiningFatigue),
        "increase_damage" => Some(WitStatusEffectType::Strength),
        "heal" => Some(WitStatusEffectType::InstantHealth),
        "harm" => Some(WitStatusEffectType::InstantDamage),
        "jump" => Some(WitStatusEffectType::JumpBoost),
        "confusion" => Some(WitStatusEffectType::Nausea),
        "damage_resistance" => Some(WitStatusEffectType::Resistance),
        _ => None,
    }
}

fn resolve_attribute(name: &str) -> Option<WitAttribute> {
    let clean = name
        .trim()
        .strip_prefix("minecraft:")
        .unwrap_or(name.trim())
        .to_ascii_lowercase();
    let normalized = clean
        .strip_prefix("generic.")
        .or_else(|| clean.strip_prefix("generic_"))
        .or_else(|| clean.strip_prefix("player."))
        .or_else(|| clean.strip_prefix("player_"))
        .or_else(|| clean.strip_prefix("zombie."))
        .or_else(|| clean.strip_prefix("zombie_"))
        .unwrap_or(&clean)
        .replace('.', "_");
    attribute_from_name(&normalized)
}

fn entity_custom_name(entity: &WitEntity) -> String {
    entity
        .get_custom_name()
        .map(|c| c.get_text())
        .unwrap_or_default()
}

fn build_entity_info_from_player(player: &WitPlayer) -> EntityInfoResponse {
    let (x, y, z) = player.get_position();
    EntityInfoResponse {
        uuid: Some(Uuid {
            value: from_wit_uuid(player.get_id()).to_string(),
        }),
        entity_id: player.as_entity().get_id() as i32,
        entity_type: "player".to_string(),
        world_uuid: Some(Uuid {
            value: from_wit_uuid(player.get_world().get_uuid()).to_string(),
        }),
        x,
        y,
        z,
        yaw: player.get_yaw(),
        pitch: player.get_pitch(),
        custom_name: player.get_name(),
        is_player: true,
        found: true,
    }
}

fn build_entity_info_from_entity(entity: &WitEntity) -> EntityInfoResponse {
    let (x, y, z) = entity.get_position();
    EntityInfoResponse {
        uuid: Some(Uuid {
            value: from_wit_uuid(entity.get_uuid()).to_string(),
        }),
        entity_id: entity.get_id() as i32,
        entity_type: entity_type_to_name(entity.get_type()).to_string(),
        world_uuid: Some(Uuid {
            value: from_wit_uuid(entity.get_world().get_uuid()).to_string(),
        }),
        x,
        y,
        z,
        yaw: entity.get_yaw(),
        pitch: entity.get_pitch(),
        custom_name: entity_custom_name(entity),
        is_player: false,
        found: true,
    }
}

pub fn ffi_native_bridge_get_entity_health_impl(request: Uuid) -> Option<EntityHealthResponse> {
    if let Some(res) = with_player(Some(&request), |player| EntityHealthResponse {
        health: f64::from(player.get_health()),
        max_health: f64::from(player.get_max_health()),
        absorption: f64::from(player.get_absorption()),
    }) {
        return Some(res);
    }

    let uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(uuid)?;
    let living = entity.as_living()?;
    Some(EntityHealthResponse {
        health: f64::from(living.get_health()),
        max_health: f64::from(living.get_max_health()),
        absorption: f64::from(living.get_absorption()),
    })
}

pub fn ffi_native_bridge_get_entity_id_impl(request: Uuid) -> Option<GetEntityIdResponse> {
    if let Some(id) = with_player(Some(&request), |player| player.as_entity().get_id() as i32) {
        return Some(GetEntityIdResponse { entity_id: id });
    }

    let uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(uuid)?;
    Some(GetEntityIdResponse {
        entity_id: entity.get_id() as i32,
    })
}

pub fn ffi_native_bridge_get_entity_uuid_impl(
    request: GetEntityUuidRequest,
) -> Option<GetEntityUuidResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let id = request.entity_id;

    for player in ctx.server.get_all_players() {
        if player.as_entity().get_id() as i32 == id {
            let (x, y, z) = player.get_position();
            return Some(GetEntityUuidResponse {
                uuid: Some(Uuid {
                    value: from_wit_uuid(player.get_id()).to_string(),
                }),
                entity_type: "player".to_string(),
                world_uuid: Some(Uuid {
                    value: from_wit_uuid(player.get_world().get_uuid()).to_string(),
                }),
                x,
                y,
                z,
                yaw: player.get_yaw(),
                pitch: player.get_pitch(),
                custom_name: player.get_name(),
                is_player: true,
            });
        }
    }

    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_id(id) {
            let (x, y, z) = entity.get_position();
            return Some(GetEntityUuidResponse {
                uuid: Some(Uuid {
                    value: from_wit_uuid(entity.get_uuid()).to_string(),
                }),
                entity_type: entity_type_to_name(entity.get_type()).to_string(),
                world_uuid: Some(Uuid {
                    value: from_wit_uuid(world.get_uuid()).to_string(),
                }),
                x,
                y,
                z,
                yaw: entity.get_yaw(),
                pitch: entity.get_pitch(),
                custom_name: entity_custom_name(&entity),
                is_player: false,
            });
        }
    }

    None
}

pub fn ffi_native_bridge_get_entity_info_impl(
    request: GetEntityInfoRequest,
) -> Option<EntityInfoResponse> {
    if let Some(ref proto_uuid) = request.uuid
        && !proto_uuid.value.is_empty()
    {
        if let Some(info) = with_player(Some(proto_uuid), build_entity_info_from_player) {
            return Some(info);
        }
        if let Ok(target_uuid) = uuid::Uuid::parse_str(&proto_uuid.value)
            && let Some(entity) = find_entity(target_uuid)
        {
            return Some(build_entity_info_from_entity(&entity));
        }
    }

    if request.entity_id > 0 {
        let ctx = CALLBACK_CONTEXT.get()?;
        for player in ctx.server.get_all_players() {
            if player.as_entity().get_id() as i32 == request.entity_id {
                return Some(build_entity_info_from_player(&player));
            }
        }
        for world in ctx.server.get_all_worlds() {
            if let Some(entity) = world.get_entity_by_id(request.entity_id) {
                return Some(build_entity_info_from_entity(&entity));
            }
        }
    }

    Some(EntityInfoResponse {
        uuid: None,
        entity_id: 0,
        entity_type: String::new(),
        world_uuid: None,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        custom_name: String::new(),
        is_player: false,
        found: false,
    })
}

pub fn ffi_native_bridge_set_entity_health_impl(request: SetEntityHealthRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        player.set_health(request.health as f32);
    }) {
        return Some(());
    }

    let uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(uuid)?;
    let living = entity.as_living()?;
    living.set_health(request.health as f32);
    Some(())
}

pub fn ffi_native_bridge_damage_entity_impl(request: DamageEntityRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let raw_amount = (request.amount as f32).max(0.0);

    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        let mut remaining = raw_amount;
        let abs = player.get_absorption();
        if abs > 0.0 && remaining > 0.0 {
            let absorbed = abs.min(remaining);
            player.set_absorption(abs - absorbed);
            remaining -= absorbed;
        }
        let current = player.get_health();
        player.set_health((current - remaining).max(0.0));
        player.send_hurt_animation(player.get_yaw());
    }) {
        return Some(());
    }

    let uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(uuid)?;
    let living = entity.as_living()?;
    let mut remaining = raw_amount;
    let abs = living.get_absorption();
    if abs > 0.0 && remaining > 0.0 {
        let absorbed = abs.min(remaining);
        living.set_absorption(abs - absorbed);
        remaining -= absorbed;
    }
    let current = living.get_health();
    living.set_health((current - remaining).max(0.0));
    Some(())
}

pub fn ffi_native_bridge_get_entity_velocity_impl(request: Uuid) -> Option<EntityVelocityResponse> {
    if let Some(res) = with_player(Some(&request), |player| {
        let (x, y, z) = player.as_entity().get_velocity();
        EntityVelocityResponse { x, y, z }
    }) {
        return Some(res);
    }

    let uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(uuid)?;
    let (x, y, z) = entity.get_velocity();
    Some(EntityVelocityResponse { x, y, z })
}

pub fn ffi_native_bridge_set_entity_velocity_impl(request: SetEntityVelocityRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let velocity = (request.x, request.y, request.z);
    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        player.set_velocity(velocity);
    }) {
        return Some(());
    }

    let uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(uuid)?;
    entity.set_velocity(velocity);
    Some(())
}

pub fn ffi_native_bridge_set_entity_pose_impl(request: SetEntityPoseRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let pose = match request.pose.to_uppercase().as_str() {
        "FALL_FLYING" => WitEntityPose::FallFlying,
        "SLEEPING" => WitEntityPose::Sleeping,
        "SWIMMING" => WitEntityPose::Swimming,
        "SPIN_ATTACK" => WitEntityPose::SpinAttack,
        "SNEAKING" | "CROUCHING" => WitEntityPose::Crouching,
        "LONG_JUMPING" => WitEntityPose::LongJumping,
        "DYING" => WitEntityPose::Dying,
        "CROAKING" => WitEntityPose::Croaking,
        "USING_TONGUE" => WitEntityPose::UsingTongue,
        "SITTING" => WitEntityPose::Sitting,
        "ROARING" => WitEntityPose::Roaring,
        "SNIFFING" => WitEntityPose::Sniffing,
        "EMERGING" => WitEntityPose::Emerging,
        "DIGGING" => WitEntityPose::Digging,
        "SLIDING" => WitEntityPose::Sliding,
        "SHOOTING" => WitEntityPose::Shooting,
        "INHALING" => WitEntityPose::Inhaling,
        _ => WitEntityPose::Standing,
    };

    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        player.as_entity().set_pose(pose);
    }) {
        return Some(());
    }

    let uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    if let Some(entity) = find_entity(uuid) {
        entity.set_pose(pose);
    }

    Some(())
}

pub fn ffi_native_bridge_get_gamemode_impl(request: Uuid) -> Option<GetGamemodeResponse> {
    with_player(Some(&request), |player| GetGamemodeResponse {
        gamemode: gamemode_to_i32(player.get_gamemode()),
    })
}

pub fn ffi_native_bridge_set_gamemode_impl(request: SetGamemodeRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        if let Some(gamemode) = gamemode_from_i32(request.gamemode) {
            let _ = player.set_gamemode(gamemode);
        }
    })
}

pub fn ffi_native_bridge_teleport_entity_impl(request: TeleportEntityRequest) -> Option<()> {
    let loc = request.location?;
    let pos = loc.position?;
    let yaw = loc.yaw;
    let pitch = loc.pitch;
    let requested_world_uuid = loc
        .world
        .as_ref()
        .and_then(|w| w.uuid.as_ref())
        .and_then(|u| uuid::Uuid::parse_str(&u.value).ok());

    if let Some(()) = with_player(request.uuid.as_ref(), |player| {
        let _guard = NativeBridgeWriteGuard::enter();
        let target_world = requested_world_uuid
            .and_then(find_world_exact)
            .unwrap_or_else(|| player.get_world());
        player.teleport((pos.x, pos.y, pos.z), Some(yaw), Some(pitch), target_world);
    }) {
        return Some(());
    }

    let uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(uuid)?;
    let target_world = requested_world_uuid
        .and_then(find_world_exact)
        .unwrap_or_else(|| entity.get_world());
    let _guard = NativeBridgeWriteGuard::enter();
    entity.teleport_with_rotation((pos.x, pos.y, pos.z), yaw, pitch, target_world);
    Some(())
}

pub fn ffi_native_bridge_remove_entity_impl(request: Uuid) -> Option<()> {
    let uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    if let Some(entity) = find_entity(uuid) {
        entity.remove();
    }
    Some(())
}

pub fn ffi_native_bridge_is_on_ground_impl(request: Uuid) -> Option<IsOnGroundResponse> {
    if let Some(res) = with_player(Some(&request), |player| IsOnGroundResponse {
        on_ground: player.is_on_ground(),
    }) {
        return Some(res);
    }

    let uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(uuid)?;
    Some(IsOnGroundResponse {
        on_ground: entity.is_on_ground(),
    })
}

pub fn ffi_native_bridge_get_player_locale_impl(request: Uuid) -> Option<GetPlayerLocaleResponse> {
    with_player(Some(&request), |player| GetPlayerLocaleResponse {
        locale: player.get_locale(),
    })
}

pub fn ffi_native_bridge_is_op_impl(request: Uuid) -> Option<IsOpResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let player_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let wit_uuid = to_wit_uuid(player_uuid);
    let op_mgr = ctx.server.get_op_manager();
    let op_lvl = perm_level_to_i32(ctx.server.get_op_permission_level());

    let is_op = with_player(Some(&request), |player| {
        let perm_lvl = perm_level_to_i32(player.get_permission_level());
        perm_lvl >= op_lvl || perm_lvl > 0 || op_mgr.is_op(wit_uuid)
    })
    .unwrap_or_else(|| op_mgr.is_op(wit_uuid));

    Some(IsOpResponse { is_op })
}

pub fn ffi_native_bridge_set_op_impl(request: SetOpRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let is_op = request.is_op;
    let uuid_str = request.uuid.as_ref()?.value.clone();
    let player_uuid = uuid::Uuid::parse_str(&uuid_str).ok()?;
    let wit_uuid = to_wit_uuid(player_uuid);
    let op_lvl = ctx.server.get_op_permission_level();
    let op_mgr = ctx.server.get_op_manager();

    let mut player_name = String::new();
    with_player(request.uuid.as_ref(), |player| {
        player_name = player.get_name();
    });

    if is_op {
        op_mgr.op_player(&player_name, wit_uuid, op_lvl, false);
    } else {
        let _ = op_mgr.deop_player(wit_uuid);
    }

    with_player(request.uuid.as_ref(), |player| {
        let lvl = if is_op {
            op_lvl
        } else {
            WitPermissionLevel::Zero
        };
        player.set_permission_level(lvl);
    });

    Some(())
}

pub fn ffi_native_bridge_get_food_level_impl(request: Uuid) -> Option<GetFoodLevelResponse> {
    with_player(Some(&request), |player| GetFoodLevelResponse {
        food_level: i32::from(player.get_food_level()),
        saturation: player.get_saturation(),
        exhaustion: player.get_exhaustion(),
    })
}

pub fn ffi_native_bridge_set_food_level_impl(request: SetFoodLevelRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        let food_level = request.food_level.clamp(0, 20) as u8;
        player.set_food_level(food_level);
        player.send_health();
    })
}

pub fn ffi_native_bridge_set_saturation_impl(request: SetSaturationRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.set_saturation(request.saturation);
        player.send_health();
    })
}

pub fn ffi_native_bridge_set_exhaustion_impl(request: SetExhaustionRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.set_exhaustion(request.exhaustion);
    })
}

pub fn ffi_native_bridge_get_experience_impl(request: Uuid) -> Option<GetExperienceResponse> {
    with_player(Some(&request), |player| GetExperienceResponse {
        level: player.get_experience_level(),
        progress: player.get_experience_progress(),
        total_experience: player.get_experience_points(),
    })
}

pub fn ffi_native_bridge_set_experience_impl(request: SetExperienceRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.set_experience_level(request.level);
        player.set_experience_progress(request.progress);
        player.set_experience_points(request.total_experience);
    })
}

pub fn ffi_native_bridge_kick_player_impl(request: KickPlayerRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if let Some(java) = player.as_java() {
            let reason = WitTextComponent::from_legacy_string(&request.message);
            java.kick(WitJavaKickOptions {
                reason,
                log_to_console: true,
                teardown_policy: WitSocketTeardownPolicy::Graceful,
            });
        }
    })
}

pub fn ffi_native_bridge_send_title_impl(request: SendTitleRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if request.fade_in >= 0 && request.stay >= 0 && request.fade_out >= 0 {
            player.send_title_animation(request.fade_in, request.stay, request.fade_out);
        }
        if !request.title.is_empty() {
            player.show_title(WitTextComponent::from_legacy_string(&request.title));
        }
        if !request.subtitle.is_empty() {
            player.show_subtitle(WitTextComponent::from_legacy_string(&request.subtitle));
        }
    })
}

pub fn ffi_native_bridge_send_action_bar_impl(request: SendActionBarRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.send_system_message(WitTextComponent::from_legacy_string(&request.message), true);
    })
}

pub fn ffi_native_bridge_reset_title_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.reset_title();
    })
}

pub fn ffi_native_bridge_set_display_name_impl(request: SetDisplayNameRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if request.display_name.is_empty() {
            player.clear_display_name();
        } else {
            player.set_display_name(WitTextComponent::from_legacy_string(&request.display_name));
        }
    })
}

pub fn ffi_native_bridge_set_player_list_name_impl(
    request: SetPlayerListNameRequest,
) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let comp = if request.list_name.is_empty() {
            None
        } else {
            Some(WitTextComponent::from_legacy_string(&request.list_name))
        };
        player.set_tab_list_name(comp);
    })
}

pub fn ffi_native_bridge_set_player_list_header_footer_impl(
    request: SetPlayerListHeaderFooterRequest,
) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let h = WitTextComponent::from_legacy_string(&request.header);
        let f = WitTextComponent::from_legacy_string(&request.footer);
        player.set_tab_list_header_footer(h, f);
    })
}

pub fn ffi_native_bridge_get_player_pose_state_impl(
    request: Uuid,
) -> Option<GetPlayerPoseStateResponse> {
    with_player(Some(&request), |player| {
        let entity = player.as_entity();
        GetPlayerPoseStateResponse {
            is_sneaking: player.is_sneaking(),
            is_sprinting: player.is_sprinting(),
            is_gliding: entity.is_fall_flying(),
            is_swimming: entity.is_swimming(),
            is_sleeping: player.is_sleeping(),
        }
    })
}

pub fn ffi_native_bridge_set_sneaking_impl(request: SetSneakingRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        player.set_sneaking(request.sneaking);
    })
}

pub fn ffi_native_bridge_set_sprinting_impl(request: SetSprintingRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        player.set_sprinting(request.sprinting);
    })
}

pub fn ffi_native_bridge_set_player_time_impl(request: SetPlayerTimeRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.set_player_time(request.time.max(0) as u64, request.relative);
    })
}

pub fn ffi_native_bridge_reset_player_time_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.reset_player_time();
    })
}

pub fn ffi_native_bridge_set_player_weather_impl(request: SetPlayerWeatherRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let weather = if request.weather == 1 {
            WitPlayerWeather::Downfall
        } else {
            WitPlayerWeather::Clear
        };
        player.set_player_weather(weather);
    })
}

pub fn ffi_native_bridge_reset_player_weather_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.reset_player_weather();
    })
}

pub fn ffi_native_bridge_get_player_time_weather_impl(
    request: Uuid,
) -> Option<GetPlayerTimeWeatherResponse> {
    with_player(Some(&request), |player| {
        let player_time_opt = player.get_player_time();
        let time_relative = player.is_player_time_relative();
        let player_weather = match player.get_player_weather() {
            Some(WitPlayerWeather::Clear) => 0,
            Some(WitPlayerWeather::Downfall) => 1,
            None => -1,
        };
        GetPlayerTimeWeatherResponse {
            has_player_time: player_time_opt.is_some(),
            player_time: player_time_opt.unwrap_or(0) as i64,
            time_relative,
            player_weather,
        }
    })
}

pub fn ffi_native_bridge_set_compass_target_impl(request: SetCompassTargetRequest) -> Option<()> {
    let pos = request.position?;
    if let Some(uuid_str) = request.uuid.as_ref().map(|u| &u.value)
        && let Ok(player_uuid) = uuid::Uuid::parse_str(uuid_str)
    {
        PLAYER_COMPASS_TARGETS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(player_uuid, (pos.x, pos.y, pos.z));
    }
    with_player(request.uuid.as_ref(), |player| {
        player.set_compass_target((pos.x, pos.y, pos.z));
    })
}

pub fn ffi_native_bridge_get_compass_target_impl(request: Uuid) -> Option<Vec3> {
    if let Ok(player_uuid) = uuid::Uuid::parse_str(&request.value)
        && let Some(&(x, y, z)) = PLAYER_COMPASS_TARGETS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&player_uuid)
    {
        return Some(Vec3 { x, y, z });
    }
    with_player(Some(&request), |player| {
        let (x, y, z) = player.get_compass_target();
        Vec3 { x, y, z }
    })
}

pub fn ffi_native_bridge_set_respawn_point_impl(request: SetRespawnPointRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        if request.clear {
            player.clear_respawn_location();
            return;
        }
        let Some(pos) = request.position else {
            return;
        };
        let block_pos = WitBlockPos {
            x: pos.x as i32,
            y: pos.y as i32,
            z: pos.z as i32,
        };
        let world = request
            .world_uuid
            .as_ref()
            .and_then(|u| uuid::Uuid::parse_str(&u.value).ok())
            .and_then(find_world_exact)
            .unwrap_or_else(|| player.get_world());
        player.set_respawn_location_full(
            world,
            block_pos,
            request.yaw,
            request.pitch,
            request.force,
        );
    })
}

pub fn ffi_native_bridge_get_respawn_point_impl(request: Uuid) -> Option<Location> {
    let ctx = CALLBACK_CONTEXT.get()?;
    with_player(Some(&request), |player| {
        let (pos, yaw, pitch, world_uuid) = match player.get_respawn_location_full() {
            Some((dim_name, bp, yaw, pitch)) => {
                let matched_world_uuid = ctx
                    .server
                    .get_all_worlds()
                    .into_iter()
                    .find(|w| w.get_dimension() == dim_name)
                    .map_or_else(
                        || from_wit_uuid(player.get_world().get_uuid()).to_string(),
                        |w| from_wit_uuid(w.get_uuid()).to_string(),
                    );
                (
                    Vec3 {
                        x: f64::from(bp.x),
                        y: f64::from(bp.y),
                        z: f64::from(bp.z),
                    },
                    yaw,
                    pitch,
                    matched_world_uuid,
                )
            }
            None => {
                let world = player.get_world();
                let spawn = world.get_spawn_location();
                (
                    Vec3 {
                        x: f64::from(spawn.pos.x),
                        y: f64::from(spawn.pos.y),
                        z: f64::from(spawn.pos.z),
                    },
                    spawn.yaw,
                    spawn.pitch,
                    from_wit_uuid(world.get_uuid()).to_string(),
                )
            }
        };
        Location {
            position: Some(pos),
            yaw,
            pitch,
            world: Some(ProtoWorld {
                uuid: Some(Uuid { value: world_uuid }),
            }),
        }
    })
}

pub fn ffi_native_bridge_stop_sound_impl(request: StopSoundRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let sound = if request.sound.is_empty() {
            None
        } else {
            Some(request.sound.as_str())
        };
        let category = if request.category.is_empty() {
            None
        } else {
            sound_category_from_name(&request.category)
        };
        player.stop_custom_sound(sound, category);
    })
}

pub fn ffi_native_bridge_send_block_change_impl(request: SendBlockChangeRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let state_id = parse_block_state_id(&request.block_state);
        player.send_block_change(
            WitBlockPos {
                x: request.x,
                y: request.y,
                z: request.z,
            },
            state_id,
        );
    })
}

pub fn ffi_native_bridge_send_resource_pack_impl(request: SendResourcePackRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        let Some(java) = player.as_java() else {
            return;
        };
        let id = request
            .pack_id
            .as_ref()
            .and_then(|u| uuid::Uuid::parse_str(&u.value).ok())
            .unwrap_or_else(uuid::Uuid::new_v4);
        let prompt_message = if request.prompt.is_empty() {
            None
        } else {
            Some(WitTextComponent::from_legacy_string(&request.prompt))
        };
        java.send_resource_pack(WitJavaResourcePack {
            id: to_wit_uuid(id),
            url: request.url,
            hash: request.hash,
            forced: request.required,
            prompt_message,
        });
    })
}

pub fn ffi_native_bridge_get_player_connection_info_impl(
    request: Uuid,
) -> Option<PlayerConnectionInfoResponse> {
    with_player(Some(&request), |player| {
        let ping = player.get_ping() as i32;
        let address = player.get_ip();
        let port = i32::from(player.get_port());
        let client_brand = player
            .as_java()
            .map_or_else(|| "vanilla".to_string(), |j| j.get_brand());
        PlayerConnectionInfoResponse {
            ping,
            address,
            port,
            client_brand,
        }
    })
}

pub fn ffi_native_bridge_send_game_event_impl(request: SendGameEventRequest) -> Option<()> {
    let event = match request.event_type {
        0 => WitClientGameEvent::NoRespawnBlockAvailable,
        1 => WitClientGameEvent::BeginRaining,
        2 => WitClientGameEvent::EndRaining,
        3 => WitClientGameEvent::ChangeGameMode,
        4 => WitClientGameEvent::WinGame,
        5 => WitClientGameEvent::DemoEvent,
        6 => WitClientGameEvent::ArrowHitPlayer,
        7 => WitClientGameEvent::RainLevelChange,
        8 => WitClientGameEvent::ThunderLevelChange,
        9 => WitClientGameEvent::PlayPufferfishStringSound,
        10 => WitClientGameEvent::PlayElderGuardianMobAppearance,
        11 => WitClientGameEvent::EnabledRespawnScreen,
        12 => WitClientGameEvent::LimitedCrafting,
        13 => WitClientGameEvent::StartWaitingChunks,
        _ => return Some(()),
    };
    with_player(request.uuid.as_ref(), |player| {
        if let Some(java) = player.as_java() {
            java.send_game_event(event, request.value);
        }
    })
}

pub fn ffi_native_bridge_send_raw_packet_impl(request: SendRawPacketRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if let Some(java) = player.as_java() {
            java.send_raw_packet_data_unobserved(&request.payload);
        }
    })
}

pub fn ffi_native_bridge_set_cooldown_impl(request: SetCooldownRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        player.start_cooldown(&request.item_group, request.duration_ticks);
    })
}

pub fn ffi_native_bridge_get_cooldown_impl(
    request: GetCooldownRequest,
) -> Option<GetCooldownResponse> {
    with_player(request.uuid.as_ref(), |player| {
        let cooldown = player.get_cooldown(&request.item_group);
        let is_on_cooldown = player.is_on_cooldown(&request.item_group);
        let remaining_ticks = player.get_item_cooldown(&request.item_group).unwrap_or(0);
        GetCooldownResponse {
            cooldown,
            is_on_cooldown,
            remaining_ticks,
        }
    })
}

pub fn ffi_native_bridge_open_ender_chest_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.open_ender_chest();
    })
}

pub fn ffi_native_bridge_update_inventory_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.get_inventory().sync();
    })
}

// --- Extended Entity & LivingEntity Coverage ---

pub fn ffi_native_bridge_get_potion_effects_impl(
    request: Uuid,
) -> Option<GetPotionEffectsResponse> {
    let target_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;
    let effects = living
        .get_active_effects()
        .into_iter()
        .map(|eff| PotionEffectProto {
            effect_type: format!("minecraft:{}", status_effect_to_name(eff.effect_type)),
            duration: eff.duration as i32,
            amplifier: i32::from(eff.amplifier),
            ambient: eff.ambient,
            show_particles: eff.show_particles,
            show_icon: eff.show_icon,
        })
        .collect();
    Some(GetPotionEffectsResponse { effects })
}

pub fn ffi_native_bridge_add_potion_effect_impl(request: AddPotionEffectRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let proto_eff = request.effect?;
    let effect_type = resolve_status_effect(&proto_eff.effect_type)?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;

    living.add_effect(WitStatusEffectInstance {
        effect_type,
        duration: proto_eff.duration.max(0) as u32,
        amplifier: proto_eff.amplifier.clamp(0, 255) as u8,
        ambient: proto_eff.ambient,
        show_particles: proto_eff.show_particles,
        show_icon: proto_eff.show_icon,
    });
    Some(())
}

pub fn ffi_native_bridge_remove_potion_effect_impl(
    request: RemovePotionEffectRequest,
) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let effect_type = resolve_status_effect(&request.effect_type)?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;
    let _ = living.remove_effect(effect_type);
    Some(())
}

pub fn ffi_native_bridge_clear_potion_effects_impl(request: Uuid) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let target_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;
    living.clear_effects();
    Some(())
}

pub fn ffi_native_bridge_get_entity_attribute_impl(
    request: GetEntityAttributeRequest,
) -> Option<GetEntityAttributeResponse> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let Some(attr) = resolve_attribute(&request.attribute) else {
        return Some(GetEntityAttributeResponse {
            base_value: 0.0,
            value: 0.0,
            modifiers: Vec::new(),
            found: false,
        });
    };
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;

    let base_value = living.get_attribute_base(attr);
    let value = living.get_attribute_value(attr);
    let modifiers = living
        .get_attribute_modifiers(attr)
        .into_iter()
        .map(|m| AttributeModifierProto {
            id: m.id,
            amount: m.amount,
            operation: match m.operation {
                WitModifierOperation::Add => 0,
                WitModifierOperation::MultiplyBase => 1,
                WitModifierOperation::MultiplyTotal => 2,
            },
        })
        .collect();

    Some(GetEntityAttributeResponse {
        base_value,
        value,
        modifiers,
        found: true,
    })
}

pub fn ffi_native_bridge_set_entity_attribute_base_impl(
    request: SetEntityAttributeBaseRequest,
) -> Option<()> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let attr = resolve_attribute(&request.attribute)?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;

    if attr == WitAttribute::MaxHealth {
        living.set_max_health(request.base_value as f32);
        with_player_uuid(target_uuid, |player| {
            player.send_health();
        });
    } else {
        living.set_attribute_base(attr, request.base_value);
    }
    Some(())
}

pub fn ffi_native_bridge_modify_entity_attribute_modifier_impl(
    request: ModifyEntityAttributeModifierRequest,
) -> Option<()> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let attr = resolve_attribute(&request.attribute)?;
    let proto_mod = request.modifier?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;

    if request.remove {
        living.remove_attribute_modifier(attr, &proto_mod.id);
    } else {
        let operation = match proto_mod.operation {
            1 => WitModifierOperation::MultiplyBase,
            2 => WitModifierOperation::MultiplyTotal,
            _ => WitModifierOperation::Add,
        };
        living.add_attribute_modifier(
            attr,
            &WitAttributeModifier {
                id: proto_mod.id,
                amount: proto_mod.amount,
                operation,
            },
        );
    }
    if attr == WitAttribute::MaxHealth {
        with_player_uuid(target_uuid, |player| {
            player.send_health();
        });
    }
    Some(())
}

pub fn ffi_native_bridge_set_entity_absorption_impl(
    request: SetEntityAbsorptionRequest,
) -> Option<()> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;
    living.set_absorption((request.absorption as f32).max(0.0));
    with_player_uuid(target_uuid, |player| {
        player.send_health();
    });
    Some(())
}

pub fn ffi_native_bridge_get_entity_metadata_impl(request: Uuid) -> Option<EntityMetadataResponse> {
    let target_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(target_uuid)?;

    Some(EntityMetadataResponse {
        custom_name: entity_custom_name(&entity),
        custom_name_visible: entity.is_custom_name_visible(),
        fire_ticks: entity.get_fire_ticks(),
        visual_fire: entity.has_visual_fire(),
        freeze_ticks: entity.get_freeze_ticks(),
        air_supply: entity.get_remaining_air(),
        glowing: entity.is_glowing(),
        invisible: entity.is_invisible(),
        silent: entity.is_silent(),
        no_gravity: !entity.has_gravity(),
        invulnerable: entity.is_invulnerable(),
        fall_distance: entity.get_fall_distance(),
        swimming: entity.is_swimming(),
        gliding: entity.is_fall_flying(),
        scoreboard_tags: entity.get_scoreboard_tags(),
    })
}

pub fn ffi_native_bridge_set_entity_metadata_impl(request: SetEntityMetadataRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(target_uuid)?;

    if request.clear_custom_name == Some(true) {
        entity.clear_custom_name();
    } else if let Some(ref name) = request.custom_name {
        entity.set_custom_name(WitTextComponent::from_legacy_string(name));
    }
    if let Some(visible) = request.custom_name_visible {
        entity.set_custom_name_visible(visible);
    }
    if let Some(fire_ticks) = request.fire_ticks {
        entity.set_fire_ticks(fire_ticks);
        entity.set_on_fire(fire_ticks > 0);
    }
    if let Some(visual_fire) = request.visual_fire {
        entity.set_visual_fire(visual_fire);
    }
    if let Some(freeze_ticks) = request.freeze_ticks {
        entity.set_freeze_ticks(freeze_ticks);
    }
    if let Some(air_supply) = request.air_supply {
        entity.set_remaining_air(air_supply);
    }
    if let Some(glowing) = request.glowing {
        entity.set_glowing(glowing);
    }
    if let Some(invisible) = request.invisible {
        entity.set_invisible(invisible);
    }
    if let Some(silent) = request.silent {
        entity.set_silent(silent);
    }
    if let Some(no_gravity) = request.no_gravity {
        entity.set_has_gravity(!no_gravity);
    }
    if let Some(invulnerable) = request.invulnerable {
        entity.set_invulnerable(invulnerable);
    }
    if let Some(fall_distance) = request.fall_distance {
        entity.set_fall_distance(fall_distance);
    }
    if let Some(swimming) = request.swimming {
        entity.set_swimming(swimming);
    }
    if let Some(gliding) = request.gliding {
        entity.set_fall_flying(gliding);
    }
    if request.yaw.is_some() || request.pitch.is_some() {
        let yaw = request.yaw.unwrap_or_else(|| entity.get_yaw());
        let pitch = request.pitch.unwrap_or_else(|| entity.get_pitch());
        entity.set_rotation(yaw, pitch);
    }

    Some(())
}

pub fn ffi_native_bridge_modify_scoreboard_tag_impl(
    request: ModifyScoreboardTagRequest,
) -> Option<()> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(target_uuid)?;
    if request.add {
        let _ = entity.add_scoreboard_tag(&request.tag);
    } else {
        let _ = entity.remove_scoreboard_tag(&request.tag);
    }
    Some(())
}

pub fn ffi_native_bridge_get_entity_passengers_impl(
    request: Uuid,
) -> Option<EntityPassengersResponse> {
    let target_uuid = uuid::Uuid::parse_str(&request.value).ok()?;
    let entity = find_entity(target_uuid)?;

    let passenger_uuids = entity
        .get_passengers()
        .into_iter()
        .map(|p| Uuid {
            value: from_wit_uuid(p.get_uuid()).to_string(),
        })
        .collect();
    let vehicle_uuid = entity.get_vehicle().map(|v| Uuid {
        value: from_wit_uuid(v.get_uuid()).to_string(),
    });

    Some(EntityPassengersResponse {
        passenger_uuids,
        vehicle_uuid,
    })
}

pub fn ffi_native_bridge_modify_entity_passenger_impl(
    request: ModifyEntityPassengerRequest,
) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    let vehicle_uuid = uuid::Uuid::parse_str(&request.vehicle_uuid.as_ref()?.value).ok()?;
    let passenger_uuid = uuid::Uuid::parse_str(&request.passenger_uuid.as_ref()?.value).ok()?;
    let vehicle = find_entity(vehicle_uuid)?;
    let passenger = find_entity(passenger_uuid)?;

    if request.add {
        vehicle.add_passenger(passenger);
    } else {
        vehicle.remove_passenger(passenger);
    }
    Some(())
}

pub fn ffi_native_bridge_swing_entity_hand_impl(request: SwingHandRequest) -> Option<()> {
    let target_uuid = uuid::Uuid::parse_str(&request.uuid.as_ref()?.value).ok()?;
    let entity = find_entity(target_uuid)?;
    let living = entity.as_living()?;
    let hand = if request.off_hand {
        WitHand::Left
    } else {
        WitHand::Right
    };
    living.swing_hand(hand);
    Some(())
}

pub fn ffi_native_bridge_send_health_update_impl(request: Uuid) -> Option<()> {
    with_player(Some(&request), |player| {
        player.send_health();
    })
}

pub fn ffi_native_bridge_send_plugin_message_impl(request: SendPluginMessageRequest) -> Option<()> {
    with_player(request.uuid.as_ref(), |player| {
        if let Some(java) = player.as_java() {
            java.send_custom_payload(&request.channel, &request.data);
        }
    })
}

pub fn ffi_native_bridge_update_boss_bar_impl(request: UpdateBossBarRequest) -> Option<()> {
    let bossbar_uuid = uuid::Uuid::parse_str(&request.bossbar_uuid.as_ref()?.value).ok()?;
    with_player(request.player_uuid.as_ref(), |player| {
        let title = if request.action == 0 || request.action == 3 {
            Some(WitTextComponent::from_legacy_string(&request.title))
        } else {
            None
        };
        player.send_bossbar_raw(
            to_wit_uuid(bossbar_uuid),
            request.action as u8,
            title,
            request.progress,
            request.color as u8,
            request.division as u8,
            request.flags as u8,
        );
    })
}

pub fn ffi_native_bridge_set_spectator_target_impl(
    request: SetSpectatorTargetRequest,
) -> Option<()> {
    with_player(request.player_uuid.as_ref(), |player| {
        if let Some(ref target_proto) = request.target_uuid
            && !target_proto.value.is_empty()
            && let Ok(target_uuid) = uuid::Uuid::parse_str(&target_proto.value)
            && let Some(target_entity) = find_entity(target_uuid)
        {
            player.set_camera_entity_id(target_entity.get_id());
            return;
        }
        player.reset_camera();
    })
}

pub fn ffi_native_bridge_player_sleep_impl(request: PlayerSleepRequest) -> Option<()> {
    let _guard = NativeBridgeWriteGuard::enter();
    with_player(request.uuid.as_ref(), |player| {
        if request.wake_up {
            player.wake_up();
        } else {
            player.sleep(WitBlockPos {
                x: request.x,
                y: request.y,
                z: request.z,
            });
        }
    })
}

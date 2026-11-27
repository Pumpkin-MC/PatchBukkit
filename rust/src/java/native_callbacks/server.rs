use std::sync::{LazyLock, Mutex};

use crate::{
    java::native_callbacks::CALLBACK_CONTEXT,
    proto::patchbukkit::{
        common::{EmptyRequest, Uuid as ProtoUuid},
        server::{
            BanEntryProto, BroadcastMessageRequest, CreateWorldRequest, CreateWorldResponse,
            GetBanListRequest, GetBanListResponse, GetOperatorsResponse, GetWhitelistResponse,
            OperatorEntryProto, ServerInfoResponse, ServerTickInfoResponse, SetBanEntryRequest,
            SetOperatorRequest, SetServerDefaultGamemodeRequest, SetServerIdleTimeoutRequest,
            SetServerMaxPlayersRequest, SetServerMotdRequest, SetServerTickRateRequest,
            SetServerWhitelistEnforcedRequest, SetServerWhitelistRequest,
            SetWhitelistPlayerRequest, ShutdownServerRequest, UnloadWorldRequest,
            UnloadWorldResponse, WhitelistEntryProto,
        },
    },
    wit::{
        WitBanIpOptions, WitBanPlayerOptions, WitDimension, WitGameMode, WitPermissionLevel,
        WitTextComponent, from_wit_uuid, gamemode_to_bukkit_str, perm_level_from_i32,
        perm_level_to_i32, to_wit_uuid,
    },
};

static SERVER_MOTD_OVERRIDE: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static SERVER_MAX_PLAYERS_OVERRIDE: LazyLock<Mutex<Option<i32>>> =
    LazyLock::new(|| Mutex::new(None));
static SERVER_WHITELIST_ENFORCED_OVERRIDE: LazyLock<Mutex<Option<bool>>> =
    LazyLock::new(|| Mutex::new(None));

fn parse_rfc3339_unix(s: &str) -> i64 {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .map(time::OffsetDateTime::unix_timestamp)
        .unwrap_or(0)
}

fn format_unix_rfc3339(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    time::OffsetDateTime::from_unix_timestamp(ts)
        .ok()
        .and_then(|dt| {
            dt.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
}

pub fn ffi_native_bridge_get_server_info_impl(
    _request: EmptyRequest,
) -> Option<ServerInfoResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let server = &ctx.server;

    let motd = SERVER_MOTD_OVERRIDE
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| server.get_motd());
    let ip = server.get_java_ip();
    let port = i32::from(server.get_port());
    let max_players = SERVER_MAX_PLAYERS_OVERRIDE
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or(server.get_max_players() as i32);
    let view_distance = i32::from(server.get_view_distance());
    let simulation_distance = i32::from(server.get_simulation_distance());
    let allow_flight = true;
    let allow_nether = server.get_allow_nether();
    let allow_end = server.get_allow_end();
    let online_mode = server.is_online_mode();
    let hardcore = server.is_hardcore();
    let pvp = server.is_pvp_enabled();
    let has_whitelist = server.has_whitelist();
    let is_whitelist_enforced = SERVER_WHITELIST_ENFORCED_OVERRIDE
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_else(|| server.is_whitelist_enforced());
    let spawn_protection = server.get_spawn_protection_radius() as i32;
    let idle_timeout = server.get_idle_timeout();
    let default_gamemode = gamemode_to_bukkit_str(server.get_default_gamemode()).to_string();
    let mc_version = server.get_minecraft_version();

    Some(ServerInfoResponse {
        server_name: "Pumpkin".to_string(),
        version: "0.1.0".to_string(),
        bukkit_version: format!("{mc_version}-R0.1-SNAPSHOT"),
        minecraft_version: mc_version,
        motd,
        ip,
        port,
        max_players,
        view_distance,
        simulation_distance,
        allow_flight,
        allow_nether,
        allow_end,
        online_mode,
        hardcore,
        pvp,
        has_whitelist,
        is_whitelist_enforced,
        spawn_protection,
        default_gamemode,
        idle_timeout,
        generate_structures: true,
        max_world_size: 29999984,
    })
}

pub fn ffi_native_bridge_set_server_motd_impl(request: SetServerMotdRequest) -> Option<()> {
    if let Ok(mut g) = SERVER_MOTD_OVERRIDE.lock() {
        *g = Some(request.motd);
    }
    Some(())
}

pub fn ffi_native_bridge_set_server_max_players_impl(
    request: SetServerMaxPlayersRequest,
) -> Option<()> {
    if let Ok(mut g) = SERVER_MAX_PLAYERS_OVERRIDE.lock() {
        *g = Some(request.max_players);
    }
    Some(())
}

pub fn ffi_native_bridge_set_server_whitelist_impl(
    request: SetServerWhitelistRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    ctx.server
        .get_whitelist_manager()
        .set_enabled(request.enabled);
    Some(())
}

pub fn ffi_native_bridge_set_server_whitelist_enforced_impl(
    request: SetServerWhitelistEnforcedRequest,
) -> Option<()> {
    if let Ok(mut g) = SERVER_WHITELIST_ENFORCED_OVERRIDE.lock() {
        *g = Some(request.enforced);
    }
    Some(())
}

pub fn ffi_native_bridge_set_server_idle_timeout_impl(
    request: SetServerIdleTimeoutRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    ctx.server.set_idle_timeout(request.timeout_minutes);
    Some(())
}

pub fn ffi_native_bridge_set_server_default_gamemode_impl(
    request: SetServerDefaultGamemodeRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let mode = match request.gamemode.to_uppercase().as_str() {
        "CREATIVE" => WitGameMode::Creative,
        "ADVENTURE" => WitGameMode::Adventure,
        "SPECTATOR" => WitGameMode::Spectator,
        _ => WitGameMode::Survival,
    };
    ctx.server.set_default_gamemode(mode);
    Some(())
}

pub fn ffi_native_bridge_get_server_tick_info_impl(
    _request: EmptyRequest,
) -> Option<ServerTickInfoResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let info = ctx.server.get_tick_info();
    let tps_val = (1_000.0 / info.average_tick_time.max(50.0)).min(f64::from(info.tick_rate));
    let tps = vec![tps_val, tps_val, tps_val];

    Some(ServerTickInfoResponse {
        tps,
        tick_rate: info.tick_rate,
        is_frozen: info.is_frozen,
        is_sprinting: info.is_sprinting,
        is_stepping: info.is_stepping,
        average_tick_time: info.average_tick_time,
        tick_count: i64::from(info.tick_count),
        tick_times_nanos: info.tick_times_nanos,
    })
}

pub fn ffi_native_bridge_set_server_tick_rate_impl(
    request: SetServerTickRateRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    ctx.server.set_tick_rate(request.tick_rate);
    Some(())
}

pub fn ffi_native_bridge_shutdown_server_impl(request: ShutdownServerRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let server = ctx.server.clone();
    ctx.runtime.spawn(async move {
        let _ = server.shutdown(request.save);
    });
    Some(())
}

pub fn ffi_native_bridge_broadcast_message_impl(request: BroadcastMessageRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    if request.permission.is_empty() {
        let text = WitTextComponent::from_legacy_string(&request.message);
        let sender = WitTextComponent::text("Server");
        ctx.server.broadcast_message(text, sender);
    } else {
        for player in ctx.server.get_all_players() {
            if player.has_permission(&request.permission) {
                let text = WitTextComponent::from_legacy_string(&request.message);
                player.send_system_message(text, false);
            }
        }
    }
    Some(())
}

pub fn ffi_native_bridge_get_whitelist_impl(
    _request: EmptyRequest,
) -> Option<GetWhitelistResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let players = ctx
        .server
        .get_whitelist_manager()
        .list_entries()
        .into_iter()
        .map(|entry| WhitelistEntryProto {
            uuid: Some(ProtoUuid {
                value: from_wit_uuid(entry.uuid).to_string(),
            }),
            name: entry.name,
        })
        .collect();
    Some(GetWhitelistResponse { players })
}

pub fn ffi_native_bridge_set_whitelist_player_impl(
    request: SetWhitelistPlayerRequest,
) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let uuid_str = &request.uuid.as_ref()?.value;
    let target_uuid = uuid::Uuid::parse_str(uuid_str).ok()?;
    let mgr = ctx.server.get_whitelist_manager();
    if request.whitelisted {
        let _ = mgr.add_player(&request.name, to_wit_uuid(target_uuid));
    } else {
        let _ = mgr.remove_player(to_wit_uuid(target_uuid));
    }
    Some(())
}

pub fn ffi_native_bridge_get_operators_impl(
    _request: EmptyRequest,
) -> Option<GetOperatorsResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let operators = ctx
        .server
        .get_op_manager()
        .list_ops()
        .into_iter()
        .map(|op| OperatorEntryProto {
            uuid: Some(ProtoUuid {
                value: from_wit_uuid(op.uuid).to_string(),
            }),
            name: op.name,
            level: perm_level_to_i32(op.level),
            bypasses_player_limit: op.bypasses_player_limit,
        })
        .collect();
    Some(GetOperatorsResponse { operators })
}

pub fn ffi_native_bridge_set_operator_impl(request: SetOperatorRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let uuid_str = &request.uuid.as_ref()?.value;
    let target_uuid = uuid::Uuid::parse_str(uuid_str).ok()?;
    let wit_uuid = to_wit_uuid(target_uuid);
    let target_name = if request.name.is_empty() {
        ctx.server
            .get_player_by_uuid(wit_uuid)
            .map(|p| p.get_name())
            .unwrap_or_default()
    } else {
        request.name
    };
    let level = perm_level_from_i32(request.level);
    let mgr = ctx.server.get_op_manager();
    if request.is_op {
        mgr.op_player(&target_name, wit_uuid, level, false);
    } else {
        let _ = mgr.deop_player(wit_uuid);
    }
    if let Some(player) = ctx.server.get_player_by_uuid(wit_uuid) {
        let effective = if request.is_op {
            level
        } else {
            WitPermissionLevel::Zero
        };
        player.set_permission_level(effective);
    }
    Some(())
}

pub fn ffi_native_bridge_get_ban_list_impl(
    request: GetBanListRequest,
) -> Option<GetBanListResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let mgr = ctx.server.get_ban_manager();

    let entries = if request.ban_type == "IP" {
        mgr.list_ip_bans()
            .into_iter()
            .map(|entry| BanEntryProto {
                target: entry.ip,
                source: entry.source,
                created: parse_rfc3339_unix(&entry.created),
                expires: entry.expires.as_deref().map_or(0, parse_rfc3339_unix),
                reason: entry.reason,
            })
            .collect()
    } else {
        mgr.list_player_bans()
            .into_iter()
            .map(|entry| BanEntryProto {
                target: entry.name,
                source: entry.source,
                created: parse_rfc3339_unix(&entry.created),
                expires: entry.expires.as_deref().map_or(0, parse_rfc3339_unix),
                reason: entry.reason,
            })
            .collect()
    };

    Some(GetBanListResponse { entries })
}

pub fn ffi_native_bridge_set_ban_entry_impl(request: SetBanEntryRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let mgr = ctx.server.get_ban_manager();

    if let Some(entry) = request.entry {
        if request.ban_type == "IP" {
            if request.remove {
                let _ = mgr.unban_ip(&entry.target);
            } else {
                let reason = if entry.reason.is_empty() {
                    None
                } else {
                    Some(WitTextComponent::from_legacy_string(&entry.reason))
                };
                mgr.ban_ip(
                    &entry.target,
                    WitBanIpOptions {
                        reason,
                        source: (!entry.source.is_empty()).then_some(entry.source),
                        expires_at_utc: format_unix_rfc3339(entry.expires),
                        duration_seconds: None,
                        kick_matching_players: false,
                        log_to_console: false,
                    },
                );
            }
        } else {
            let target_name = entry.target.clone();
            let resolved_uuid = if let Ok(parsed) = uuid::Uuid::parse_str(&target_name) {
                parsed
            } else if let Some(player) = ctx.server.get_player_by_name(&target_name) {
                from_wit_uuid(player.get_id())
            } else {
                mgr.list_player_bans()
                    .into_iter()
                    .find(|e| e.name.eq_ignore_ascii_case(&target_name))
                    .map_or_else(uuid::Uuid::nil, |e| from_wit_uuid(e.uuid))
            };
            let wit_uuid = to_wit_uuid(resolved_uuid);

            if request.remove {
                let _ = mgr.unban_player(wit_uuid);
            } else {
                let reason = if entry.reason.is_empty() {
                    None
                } else {
                    Some(WitTextComponent::from_legacy_string(&entry.reason))
                };
                mgr.ban_player(
                    &target_name,
                    wit_uuid,
                    WitBanPlayerOptions {
                        reason,
                        source: (!entry.source.is_empty()).then_some(entry.source),
                        expires_at_utc: format_unix_rfc3339(entry.expires),
                        duration_seconds: None,
                        kick_if_online: false,
                        log_to_console: false,
                    },
                );
            }
        }
    }
    Some(())
}

pub fn ffi_native_bridge_create_world_impl(
    request: CreateWorldRequest,
) -> Option<CreateWorldResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let name = request.name;
    let dim = match request.dimension.as_str() {
        "minecraft:the_nether" => WitDimension::Nether,
        "minecraft:the_end" => WitDimension::End,
        _ => WitDimension::Overworld,
    };

    let _yield = crate::java::jvm::worker::PrimaryLockYieldGuard::enter();
    let world = ctx.server.create_world(&name, dim);
    drop(_yield);
    let world_uuid = from_wit_uuid(world.get_uuid());
    Some(CreateWorldResponse {
        world_uuid: Some(ProtoUuid {
            value: world_uuid.to_string(),
        }),
        name,
        success: true,
    })
}

pub fn ffi_native_bridge_unload_world_impl(
    request: UnloadWorldRequest,
) -> Option<UnloadWorldResponse> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let _yield = crate::java::jvm::worker::PrimaryLockYieldGuard::enter();
    let success = ctx.server.unload_world(&request.world_name).is_ok();
    Some(UnloadWorldResponse { success })
}

pub fn ffi_native_bridge_save_all_worlds_impl(_request: EmptyRequest) -> Option<()> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let _ = ctx.server.save_all();
    Some(())
}

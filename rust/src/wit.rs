#![allow(clippy::all)]

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

wit_bindgen::generate!({
    path: "../../Pumpkin/crates/pumpkin-plugin-wit/v0.2",
    world: "plugin",
    sync: true,
    pub_export_macro: true,
});

include!(concat!(env!("OUT_DIR"), "/wit_enums.rs"));

pub use self::pumpkin::plugin::attributes::{
    Attribute as WitAttribute, AttributeModifier as WitAttributeModifier,
    ModifierOperation as WitModifierOperation,
};
pub use self::pumpkin::plugin::command::{
    Arg as WitArg, ArgumentType as WitArgumentType, Command as WitCommand,
    CommandError as WitCommandError, CommandNode as WitCommandNode,
    CommandSender as WitCommandSender, CommandSenderType as WitCommandSenderType,
    CommandSuggestion as WitCommandSuggestion, CommandSuggestions as WitCommandSuggestions,
    ConsumedArgs as WitConsumedArgs, PermissionLevel as WitCommandPermissionLevel,
    StringType as WitStringType, SuggestionRequest as WitSuggestionRequest,
};
pub use self::pumpkin::plugin::common::{
    BlockPos as WitBlockPos, ClickType as WitClickType, EntityPose as WitEntityPose,
    GameMode as WitGameMode, Hand as WitHand, Position as WitPosition,
};
pub use self::pumpkin::plugin::context::Context as WitContext;
pub use self::pumpkin::plugin::damage_types::DamageType as WitDamageType;
pub use self::pumpkin::plugin::enchantments::Enchantment as WitEnchantment;
pub use self::pumpkin::plugin::entity_types::EntityType as WitEntityType;
pub use self::pumpkin::plugin::event::{
    self as wit_event, Event as WitEvent, EventPriority as WitEventPriority,
    EventType as WitEventType,
};
pub use self::pumpkin::plugin::game_rules::{
    GameRule as WitGameRule, GameRuleValue as WitGameRuleValue,
};
pub use self::pumpkin::plugin::item_stack::ItemStack as WitItemStack;
pub use self::pumpkin::plugin::logging::{self as wit_logging, Level as WitLogLevel};
pub use self::pumpkin::plugin::particles::Particle as WitParticle;
pub use self::pumpkin::plugin::permission::{
    Permission as WitPermission, PermissionDefault as WitPermissionDefault,
    PermissionLevel as WitPermissionLevel,
};
pub use self::pumpkin::plugin::player::{
    BanIpOptions as WitBanIpOptions, BanPlayerOptions as WitBanPlayerOptions,
    ClientGameEvent as WitClientGameEvent, EquipmentSlot as WitEquipmentSlot,
    JavaKickOptions as WitJavaKickOptions, JavaResourcePack as WitJavaResourcePack,
    Player as WitPlayer, PlayerAbilities as WitPlayerAbilities, PlayerWeather as WitPlayerWeather,
    SocketTeardownPolicy as WitSocketTeardownPolicy,
};
pub use self::pumpkin::plugin::server::{Dimension as WitDimension, Server as WitServer};
pub use self::pumpkin::plugin::sounds::{Sound as WitSound, SoundCategory as WitSoundCategory};
pub use self::pumpkin::plugin::status_effect::{
    StatusEffectInstance as WitStatusEffectInstance, StatusEffectType as WitStatusEffectType,
};
pub use self::pumpkin::plugin::text::TextComponent as WitTextComponent;
pub use self::pumpkin::plugin::uuid::Uuid as WitUuid;
pub use self::pumpkin::plugin::world::{
    self as wit_world, BlockFlags as WitBlockFlags, BlockState as WitBlockState,
    Entity as WitEntity, ExplosionInteraction as WitExplosionInteraction,
    HeightmapType as WitHeightmapType, LivingEntity as WitLivingEntity, World as WitWorld,
    WorldDifficulty as WitWorldDifficulty, WorldSpawnLocation as WitWorldSpawnLocation,
};

#[inline]
#[must_use]
pub fn to_wit_uuid(id: uuid::Uuid) -> WitUuid {
    let (high, low) = id.as_u64_pair();
    WitUuid { high, low }
}

#[inline]
#[must_use]
pub const fn from_wit_uuid(id: WitUuid) -> uuid::Uuid {
    uuid::Uuid::from_u64_pair(id.high, id.low)
}

#[inline]
#[must_use]
pub const fn gamemode_to_i32(mode: WitGameMode) -> i32 {
    match mode {
        WitGameMode::Survival => 0,
        WitGameMode::Creative => 1,
        WitGameMode::Adventure => 2,
        WitGameMode::Spectator => 3,
    }
}

#[inline]
#[must_use]
pub const fn gamemode_from_i32(mode: i32) -> Option<WitGameMode> {
    match mode {
        0 => Some(WitGameMode::Survival),
        1 => Some(WitGameMode::Creative),
        2 => Some(WitGameMode::Adventure),
        3 => Some(WitGameMode::Spectator),
        _ => None,
    }
}

#[inline]
#[must_use]
pub const fn gamemode_to_bukkit_str(mode: WitGameMode) -> &'static str {
    match mode {
        WitGameMode::Survival => "SURVIVAL",
        WitGameMode::Creative => "CREATIVE",
        WitGameMode::Adventure => "ADVENTURE",
        WitGameMode::Spectator => "SPECTATOR",
    }
}

#[inline]
#[must_use]
pub const fn perm_level_to_i32(level: WitPermissionLevel) -> i32 {
    match level {
        WitPermissionLevel::Zero => 0,
        WitPermissionLevel::One => 1,
        WitPermissionLevel::Two => 2,
        WitPermissionLevel::Three => 3,
        WitPermissionLevel::Four => 4,
    }
}

#[inline]
#[must_use]
pub const fn perm_level_from_i32(level: i32) -> WitPermissionLevel {
    match level {
        0 => WitPermissionLevel::Zero,
        1 => WitPermissionLevel::One,
        2 => WitPermissionLevel::Two,
        3 => WitPermissionLevel::Three,
        _ => WitPermissionLevel::Four,
    }
}

#[inline]
#[must_use]
pub const fn cmd_perm_level_to_i32(level: WitCommandPermissionLevel) -> i32 {
    match level {
        WitCommandPermissionLevel::Zero => 0,
        WitCommandPermissionLevel::One => 1,
        WitCommandPermissionLevel::Two => 2,
        WitCommandPermissionLevel::Three => 3,
        WitCommandPermissionLevel::Four => 4,
    }
}

/// Resolves a Minecraft block state string (e.g. `minecraft:oak_stairs[facing=north,half=top]`)
/// into Pumpkin's runtime `u16` block state ID using WIT `world::resolve-block-state`.
pub fn parse_block_state_id(block_state_str: &str) -> u16 {
    let clean_key = block_state_str
        .split('[')
        .next()
        .unwrap_or(block_state_str)
        .trim_start_matches("minecraft:");
    let props: Vec<(String, String)> = match block_state_str.split_once('[') {
        Some((_, props_str)) => props_str
            .trim_end_matches(']')
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect(),
        None => Vec::new(),
    };
    wit_world::resolve_block_state(clean_key, &props).unwrap_or(0)
}

/// Formats a WIT `BlockState` into a Minecraft block data string (e.g. `minecraft:stone[...]` ).
pub fn format_block_state(state: &WitBlockState) -> String {
    let key = &state.block_name;
    let mut out = if key.starts_with("minecraft:") {
        key.clone()
    } else {
        format!("minecraft:{key}")
    };
    if !state.properties.is_empty() {
        out.push('[');
        for (i, (k, v)) in state.properties.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(k);
            out.push('=');
            out.push_str(v);
        }
        out.push(']');
    }
    out
}

/// Formats a block state ID via WIT `world::block-state-to-info`.
pub fn format_block_state_id(state_id: u16) -> String {
    if let Some(info) = wit_world::block_state_to_info(state_id) {
        let mut out = if info.name.starts_with("minecraft:") {
            info.name
        } else {
            format!("minecraft:{}", info.name)
        };
        if !info.properties.is_empty() {
            out.push('[');
            for (i, (k, v)) in info.properties.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(k);
                out.push('=');
                out.push_str(v);
            }
            out.push(']');
        }
        out
    } else {
        "minecraft:air".to_string()
    }
}

/// Minimal `tracing::Subscriber` that forwards PatchBukkit logs to Pumpkin over WIT `logging.log`.
struct WitTracingSubscriber {
    next_id: AtomicU64,
}

struct MessageVisitor {
    message: String,
    fields: String,
}

impl tracing::field::Visit for MessageVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(self.fields, "{}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(self.fields, "{}={value}", field.name());
        }
    }
}

impl tracing::Subscriber for WitTracingSubscriber {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _attrs: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut visitor = MessageVisitor {
            message: String::new(),
            fields: String::new(),
        };
        event.record(&mut visitor);
        let text = if visitor.fields.is_empty() {
            visitor.message
        } else if visitor.message.is_empty() {
            visitor.fields
        } else {
            format!("{} {}", visitor.message, visitor.fields)
        };
        let level = match *event.metadata().level() {
            tracing::Level::ERROR => WitLogLevel::Error,
            tracing::Level::WARN => WitLogLevel::Warn,
            tracing::Level::INFO => WitLogLevel::Info,
            tracing::Level::DEBUG => WitLogLevel::Debug,
            tracing::Level::TRACE => WitLogLevel::Trace,
        };
        wit_logging::log(level, &text);
    }

    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

pub fn init_wit_tracing() {
    let _ = tracing::subscriber::set_global_default(WitTracingSubscriber {
        next_id: AtomicU64::new(1),
    });
}

// --- Native WIT runtime hooks (required by Pumpkin's NativeWitPluginLoader) ---

#[cfg(not(target_family = "wasm"))]
mod native_wit_rt {
    use core::ptr::NonNull;

    struct SendPtr(*mut ());
    unsafe impl Send for SendPtr {}
    unsafe impl Sync for SendPtr {}

    #[unsafe(export_name = "__pumpkin_native_wit_cabi_realloc")]
    pub unsafe extern "C" fn __pumpkin_native_wit_cabi_realloc(
        old_ptr: *mut u8,
        old_len: usize,
        align: usize,
        new_len: usize,
    ) -> *mut u8 {
        unsafe { wit_bindgen::rt::cabi_realloc(old_ptr, old_len, align, new_len) }
    }

    #[unsafe(export_name = "__pumpkin_native_wit_set_import_resolver")]
    pub unsafe extern "C" fn __pumpkin_native_wit_set_import_resolver(
        resolver: unsafe extern "C" fn(*mut (), *const u8, usize, *const u8, usize) -> *mut (),
        ctx: *mut (),
    ) {
        let ctx = SendPtr(ctx);
        unsafe {
            wit_bindgen::rt::register_import_resolver(move |module, name| {
                let ctx = &ctx;
                let ptr = resolver(
                    ctx.0,
                    module.as_ptr(),
                    module.len(),
                    name.as_ptr(),
                    name.len(),
                );
                NonNull::new(ptr)
            });
        }
    }
}

// --- WIT world exports ---

struct PatchBukkitWitGuest;

impl exports::pumpkin::plugin::metadata::Guest for PatchBukkitWitGuest {
    fn get_metadata() -> exports::pumpkin::plugin::metadata::PluginMetadata {
        exports::pumpkin::plugin::metadata::PluginMetadata {
            name: env!("CARGO_PKG_NAME").to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            authors: env!("CARGO_PKG_AUTHORS")
                .split(':')
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect(),
            description: env!("CARGO_PKG_DESCRIPTION").to_string(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }
}

impl exports::pumpkin::plugin::gametest_callbacks::Guest for PatchBukkitWitGuest {
    fn invoke_void(_callback: self::pumpkin::plugin::gametest::VoidCallbackId) {}
    fn invoke_test(
        _callback: self::pumpkin::plugin::gametest::TestCallbackId,
        _test: self::pumpkin::plugin::gametest::Test,
    ) {
    }
    fn invoke_async_test(
        _callback: self::pumpkin::plugin::gametest::AsyncTestCallbackId,
        _test: self::pumpkin::plugin::gametest::Test,
    ) {
    }
    fn invoke_block_predicate(
        _callback: self::pumpkin::plugin::gametest::BlockPredicateCallbackId,
        _permutation: self::pumpkin::plugin::gametest::BlockPermutation,
    ) -> bool {
        false
    }
    fn invoke_entity_predicate(
        _callback: self::pumpkin::plugin::gametest::EntityPredicateCallbackId,
        _entity: &WitEntity,
    ) -> bool {
        false
    }
}

impl Guest for PatchBukkitWitGuest {
    fn init_plugin() {
        crate::init_plugin_instance();
    }

    fn on_load(context: WitContext) -> Result<(), String> {
        crate::on_load_wit(context)
    }

    fn on_unload(context: WitContext) -> Result<(), String> {
        crate::on_unload_wit(context)
    }

    fn handle_event(event_id: u32, server: WitServer, event: &WitEvent) {
        crate::events::handler::handle_wit_event(event_id, &server, event);
    }

    fn handle_command(
        command_id: u32,
        sender: WitCommandSender,
        server: WitServer,
        args: WitConsumedArgs,
    ) -> Result<i32, WitCommandError> {
        crate::commands::handle_wit_command(command_id, &sender, &server, &args)
    }

    fn handle_command_suggestion(
        handler_id: u32,
        sender: WitCommandSender,
        server: WitServer,
        request: WitSuggestionRequest,
    ) -> WitCommandSuggestions {
        crate::commands::handle_wit_command_suggestion(handler_id, &sender, &server, request)
    }

    fn handle_task(_handler_id: u32, _server: WitServer) {}

    fn handle_ipc_message(
        sender: self::pumpkin::plugin::ipc::PluginId,
        message: self::pumpkin::plugin::ipc::IpcMessage,
    ) -> Result<self::pumpkin::plugin::ipc::IpcMessage, String> {
        if sender != "patchbukkit-test-harness" {
            return Err("IPC not handled by PatchBukkit".to_string());
        }
        handle_test_harness_ipc(&message)
    }

    fn handle_ai_goal_can_start(_goal_id: u32, _server: WitServer, _entity: WitEntity) -> bool {
        false
    }

    fn handle_ai_goal_should_continue(
        _goal_id: u32,
        _server: WitServer,
        _entity: WitEntity,
    ) -> bool {
        false
    }

    fn handle_ai_goal_start(_goal_id: u32, _server: WitServer, _entity: WitEntity) {}
    fn handle_ai_goal_tick(_goal_id: u32, _server: WitServer, _entity: WitEntity) {}
    fn handle_ai_goal_stop(_goal_id: u32, _server: WitServer, _entity: WitEntity) {}

    fn handle_generate_phase(
        _generator_id: u32,
        _phase: wit_world::GenerationPhase,
        _chunk: wit_world::ChunkBuffer,
    ) {
    }
}

export!(PatchBukkitWitGuest);

fn handle_test_harness_ipc(message: &[u8]) -> Result<Vec<u8>, String> {
    use crate::{
        commands::SimpleCommandSender,
        events::handler::{EventContext, JVM_READY, JvmEventPayload},
        java::jvm::worker::{fire_event_direct, get_tab_complete_direct, trigger_command_direct},
        proto::patchbukkit::events::Event as ProtoEvent,
    };
    use prost::Message as _;
    use std::sync::atomic::Ordering;

    let Some((&tag, rest)) = message.split_first() else {
        return Err("empty IPC message".to_string());
    };
    match tag {
        // 0: readiness query -> [1] if JVM_READY else [0]
        0 => Ok(vec![u8::from(JVM_READY.load(Ordering::Acquire))]),
        // 1: fire proto Event -> [plugin_len: u32be][plugin][proto Event bytes] -> proto FireEventResponse bytes
        1 => {
            if rest.len() < 4 {
                return Err("truncated FireEvent IPC".to_string());
            }
            let plugin_len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            let rest = &rest[4..];
            if rest.len() < plugin_len {
                return Err("truncated plugin name in FireEvent IPC".to_string());
            }
            let plugin_name = std::str::from_utf8(&rest[..plugin_len])
                .map_err(|e| format!("invalid UTF-8 plugin name: {e}"))?
                .to_string();
            let event = ProtoEvent::decode(&rest[plugin_len..])
                .map_err(|e| format!("invalid proto Event: {e}"))?;
            let payload = JvmEventPayload {
                event,
                context: EventContext { player: None },
            };
            let resp = fire_event_direct(payload, plugin_name)
                .ok_or_else(|| "JVM not initialized".to_string())?;
            Ok(resp.encode_to_vec())
        }
        // 2: trigger command -> [is_player: u8][uuid_len: u16be][uuid][name_len: u16be][name][is_op: u8][cmd]
        2 => {
            if rest.is_empty() {
                return Err("truncated TriggerCommand IPC".to_string());
            }
            let is_player = rest[0] != 0;
            let mut cursor = &rest[1..];
            let sender = if is_player {
                if cursor.len() < 2 {
                    return Err("truncated uuid_len".to_string());
                }
                let ulen = u16::from_be_bytes([cursor[0], cursor[1]]) as usize;
                cursor = &cursor[2..];
                if cursor.len() < ulen + 2 {
                    return Err("truncated uuid".to_string());
                }
                let uuid = std::str::from_utf8(&cursor[..ulen])
                    .map_err(|e| e.to_string())?
                    .to_string();
                cursor = &cursor[ulen..];
                let nlen = u16::from_be_bytes([cursor[0], cursor[1]]) as usize;
                cursor = &cursor[2..];
                if cursor.len() < nlen + 1 {
                    return Err("truncated name".to_string());
                }
                let name = std::str::from_utf8(&cursor[..nlen])
                    .map_err(|e| e.to_string())?
                    .to_string();
                cursor = &cursor[nlen..];
                let is_op = cursor[0] != 0;
                cursor = &cursor[1..];
                SimpleCommandSender::Player(uuid, name, is_op)
            } else {
                SimpleCommandSender::Console
            };
            let full_command = std::str::from_utf8(cursor)
                .map_err(|e| e.to_string())?
                .to_string();
            let res = trigger_command_direct(full_command, sender)
                .ok_or_else(|| "JVM not initialized".to_string())?;
            res.map(|()| Vec::new()).map_err(|e| format!("{e:#}"))
        }
        // 3: console tab complete -> [input utf8] -> JSON Vec<String>
        3 => {
            let input = std::str::from_utf8(rest)
                .map_err(|e| e.to_string())?
                .to_string();
            let res = get_tab_complete_direct(SimpleCommandSender::Console, input, None)
                .ok_or_else(|| "JVM not initialized".to_string())?;
            let suggestions: Vec<String> = res
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.suggestion)
                .collect();
            serde_json::to_vec(&suggestions).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown test harness IPC tag {other}")),
    }
}

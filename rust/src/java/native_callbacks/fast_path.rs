use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::{
    java::native_callbacks::{CALLBACK_CONTEXT, utils::with_player_uuid},
    wit::{WitBlockFlags, WitBlockPos, WitWorld, from_wit_uuid, to_wit_uuid},
};

/// Whether any virtual Netty channel on the Java side has custom pipeline handlers
/// (e.g. PacketEvents / ProtocolLib) that require forwarding inbound/outbound packets.
pub static PACKET_INTERCEPTION_ENABLED: AtomicBool = AtomicBool::new(false);

/// Panama FFM upcall stub address for `VirtualChannelManager.handlePacketUpcall`.
static PACKET_UPCALL_ADDR: AtomicUsize = AtomicUsize::new(0);

/// Panama FFM upcall stub address for `SchedulerBridge.onServerTick`.
static HEARTBEAT_UPCALL_ADDR: AtomicUsize = AtomicUsize::new(0);

type PacketUpcallFn = unsafe extern "C" fn(
    uuid_msb: i64,
    uuid_lsb: i64,
    packet_id: i32,
    payload_ptr: i64,
    payload_len: i32,
    is_outbound: i32,
) -> i32;

type HeartbeatUpcallFn = unsafe extern "C" fn();

fn find_world_by_pair(world_msb: i64, world_lsb: i64) -> Option<WitWorld> {
    let ctx = CALLBACK_CONTEXT.get()?;
    let target = uuid::Uuid::from_u64_pair(world_msb as u64, world_lsb as u64);
    let worlds = ctx.server.get_all_worlds();
    let mut fallback = None;
    for world in worlds {
        if from_wit_uuid(world.get_uuid()) == target {
            return Some(world);
        }
        if fallback.is_none() {
            fallback = Some(world);
        }
    }
    fallback
}

/// Whether `PacketReceivedEvent` and `PacketSentEvent` have been registered with Pumpkin.
static PACKET_EVENTS_REGISTERED: AtomicBool = AtomicBool::new(false);

/// Fast-path FFI entrypoint to toggle Rust-side packet event dispatch (`PacketReceivedEvent` / `PacketSentEvent`).
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_set_packet_interception(enabled: i32) {
    let enabled = enabled != 0;
    PACKET_INTERCEPTION_ENABLED.store(enabled, Ordering::Relaxed);
    if enabled
        && let Some(ctx) = CALLBACK_CONTEXT.get()
        && !PACKET_EVENTS_REGISTERED.swap(true, Ordering::AcqRel)
    {
        use crate::java::native_callbacks::events::register_wit_event;
        use crate::wit::{WitEventPriority, WitEventType};
        register_wit_event(
            &ctx.plugin_context,
            WitEventType::PacketReceived,
            WitEventPriority::Normal,
            false,
        );
        register_wit_event(
            &ctx.plugin_context,
            WitEventType::PacketSent,
            WitEventPriority::Normal,
            true,
        );
    }
}

/// Fast-path FFI entrypoint called by `NativeFastPathFfi.init` to register Panama FFM upcall stubs.
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_register_upcalls(packet_upcall_addr: i64, heartbeat_upcall_addr: i64) {
    PACKET_UPCALL_ADDR.store(packet_upcall_addr as usize, Ordering::Release);
    HEARTBEAT_UPCALL_ADDR.store(heartbeat_upcall_addr as usize, Ordering::Release);
}

/// Invokes the Java `VirtualChannelManager.handlePacketUpcall` stub directly via Panama FFM
/// without JNI method lookup, `JByteArray` allocation, or Protobuf serialization.
/// Returns `true` if the upcall stub was registered and invoked.
pub fn try_dispatch_packet_upcall(
    player_uuid: uuid::Uuid,
    packet_id: i32,
    payload: &[u8],
    is_outbound: bool,
) -> bool {
    try_dispatch_packet_upcall_result(player_uuid, packet_id, payload, is_outbound).is_some()
}

/// Like [`try_dispatch_packet_upcall`] but returns the Java result: for outbound packets `1`
/// means the Java pipeline took ownership and will write the packet out itself, in order.
/// `None` if the upcall stub is not registered.
pub fn try_dispatch_packet_upcall_result(
    player_uuid: uuid::Uuid,
    packet_id: i32,
    payload: &[u8],
    is_outbound: bool,
) -> Option<i32> {
    let addr = PACKET_UPCALL_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    let (msb, lsb) = player_uuid.as_u64_pair();
    let func: PacketUpcallFn = unsafe { std::mem::transmute(addr) };
    Some(unsafe {
        func(
            msb as i64,
            lsb as i64,
            packet_id,
            payload.as_ptr() as i64,
            payload.len() as i32,
            i32::from(is_outbound),
        )
    })
}

/// Invokes `SchedulerBridge.onServerTick` directly via a Panama FFM upcall stub if registered.
pub fn try_dispatch_heartbeat_upcall() -> bool {
    let addr = HEARTBEAT_UPCALL_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return false;
    }
    let func: HeartbeatUpcallFn = unsafe { std::mem::transmute(addr) };
    unsafe {
        func();
    }
    true
}

/// Fast-path FFI entrypoint to read a block state ID (`u16` as `i32`, or `-1` on error)
/// without Protobuf serialization or String formatting.
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_get_block_state_id(
    world_msb: i64,
    world_lsb: i64,
    x: i32,
    y: i32,
    z: i32,
) -> i32 {
    let Some(world) = find_world_by_pair(world_msb, world_lsb) else {
        return -1;
    };
    i32::from(world.get_block_state_id(WitBlockPos { x, y, z }))
}

/// Fast-path FFI entrypoint to write a block state ID (`u16`) directly
/// without Protobuf serialization or String parsing.
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_set_block_state_id(
    world_msb: i64,
    world_lsb: i64,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    apply_physics: i32,
) -> i32 {
    if !(0..=65535).contains(&state_id) {
        return 0;
    }
    let Some(world) = find_world_by_pair(world_msb, world_lsb) else {
        return 0;
    };

    let chunk_x = x.div_euclid(16);
    let chunk_z = z.div_euclid(16);
    if !world.is_chunk_loaded(chunk_x, chunk_z) {
        let _ = world.get_chunk_at_async(chunk_x, chunk_z);
    }

    let flags = if apply_physics != 0 {
        WitBlockFlags::NOTIFY_NEIGHBORS | WitBlockFlags::NOTIFY_LISTENERS
    } else {
        WitBlockFlags::NOTIFY_LISTENERS
    };
    world.set_block_state(WitBlockPos { x, y, z }, state_id as u16, flags);
    1
}

/// Fast-path FFI entrypoint to teleport an entity or player by UUID (`msb`, `lsb`).
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_teleport_entity(
    entity_msb: i64,
    entity_lsb: i64,
    world_msb: i64,
    world_lsb: i64,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
) -> i32 {
    let Some(ctx) = CALLBACK_CONTEXT.get() else {
        return 0;
    };
    let entity_uuid = uuid::Uuid::from_u64_pair(entity_msb as u64, entity_lsb as u64);
    let position = (x, y, z);

    if let Some(()) = with_player_uuid(entity_uuid, |player| {
        let target_world = if world_msb != 0 || world_lsb != 0 {
            let world_uuid = uuid::Uuid::from_u64_pair(world_msb as u64, world_lsb as u64);
            ctx.server
                .get_all_worlds()
                .into_iter()
                .find(|w| from_wit_uuid(w.get_uuid()) == world_uuid)
                .unwrap_or_else(|| player.get_world())
        } else {
            player.get_world()
        };
        player.teleport(position, Some(yaw), Some(pitch), target_world);
    }) {
        return 1;
    }

    let wit_uuid = to_wit_uuid(entity_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid) {
            let target_world = if world_msb != 0 || world_lsb != 0 {
                let world_uuid = uuid::Uuid::from_u64_pair(world_msb as u64, world_lsb as u64);
                ctx.server
                    .get_all_worlds()
                    .into_iter()
                    .find(|w| from_wit_uuid(w.get_uuid()) == world_uuid)
                    .unwrap_or(world)
            } else {
                world
            };
            entity.teleport_with_rotation(position, yaw, pitch, target_world);
            return 1;
        }
    }

    0
}

/// Fast-path FFI entrypoint to update an entity's or player's velocity by UUID (`msb`, `lsb`).
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_set_entity_velocity(
    entity_msb: i64,
    entity_lsb: i64,
    vx: f64,
    vy: f64,
    vz: f64,
) -> i32 {
    let velocity = (vx, vy, vz);
    let entity_uuid = uuid::Uuid::from_u64_pair(entity_msb as u64, entity_lsb as u64);

    if let Some(()) = with_player_uuid(entity_uuid, |player| {
        player.set_velocity(velocity);
    }) {
        return 1;
    }

    let Some(ctx) = CALLBACK_CONTEXT.get() else {
        return 0;
    };
    let wit_uuid = to_wit_uuid(entity_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid) {
            entity.set_velocity(velocity);
            return 1;
        }
    }

    0
}

/// Fast-path FFI entrypoint to read an entity's or player's live position, velocity, and rotation
/// directly into an 8-element `f64` buffer (`[x, y, z, vx, vy, vz, yaw, pitch]`).
///
/// # Safety
/// `out_ptr` must be either null or valid for writes of `8 * size_of::<f64>()` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffi_fast_sync_entity_state(
    entity_msb: i64,
    entity_lsb: i64,
    out_ptr: *mut f64,
) -> i32 {
    if out_ptr.is_null() {
        return 0;
    }
    let entity_uuid = uuid::Uuid::from_u64_pair(entity_msb as u64, entity_lsb as u64);

    if let Some(()) = with_player_uuid(entity_uuid, |player| {
        let base = player.as_entity();
        let (x, y, z) = base.get_position();
        let (vx, vy, vz) = base.get_velocity();
        let yaw = f64::from(base.get_yaw());
        let pitch = f64::from(base.get_pitch());
        unsafe {
            *out_ptr.add(0) = x;
            *out_ptr.add(1) = y;
            *out_ptr.add(2) = z;
            *out_ptr.add(3) = vx;
            *out_ptr.add(4) = vy;
            *out_ptr.add(5) = vz;
            *out_ptr.add(6) = yaw;
            *out_ptr.add(7) = pitch;
        }
    }) {
        return 1;
    }

    let Some(ctx) = CALLBACK_CONTEXT.get() else {
        return 0;
    };
    let wit_uuid = to_wit_uuid(entity_uuid);
    for world in ctx.server.get_all_worlds() {
        if let Some(entity) = world.get_entity_by_uuid(wit_uuid) {
            let (x, y, z) = entity.get_position();
            let (vx, vy, vz) = entity.get_velocity();
            let yaw = f64::from(entity.get_yaw());
            let pitch = f64::from(entity.get_pitch());
            unsafe {
                *out_ptr.add(0) = x;
                *out_ptr.add(1) = y;
                *out_ptr.add(2) = z;
                *out_ptr.add(3) = vx;
                *out_ptr.add(4) = vy;
                *out_ptr.add(5) = vz;
                *out_ptr.add(6) = yaw;
                *out_ptr.add(7) = pitch;
            }
            return 1;
        }
    }

    0
}

/// Fast-path FFI entrypoint to enqueue a raw outbound packet to a player's network connection
/// without Protobuf `SendRawPacketRequest` / `ByteString` serialization.
///
/// # Safety
/// `data_ptr` must be valid for reads of `data_len` bytes when `data_len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffi_fast_send_raw_packet(
    player_msb: i64,
    player_lsb: i64,
    data_ptr: *const u8,
    data_len: i32,
) -> i32 {
    if data_ptr.is_null() || data_len <= 0 {
        return 0;
    }
    let slice = unsafe { std::slice::from_raw_parts(data_ptr, data_len as usize) };
    let player_uuid = uuid::Uuid::from_u64_pair(player_msb as u64, player_lsb as u64);

    if let Some(()) = with_player_uuid(player_uuid, |player| {
        if let Some(java_player) = player.as_java() {
            java_player.send_raw_packet_data_unobserved(slice);
        }
    }) {
        1
    } else {
        0
    }
}

/// Fast-path FFI entrypoint to load (and optionally generate) a chunk in Pumpkin.
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_load_chunk(
    world_msb: i64,
    world_lsb: i64,
    chunk_x: i32,
    chunk_z: i32,
    generate: i32,
) -> i32 {
    let Some(world) = find_world_by_pair(world_msb, world_lsb) else {
        return 0;
    };

    if world.is_chunk_loaded(chunk_x, chunk_z) {
        return 1;
    }
    if world.load_chunk(chunk_x, chunk_z, generate != 0).is_some() {
        1
    } else {
        0
    }
}

/// Fast-path FFI entrypoint to check if a chunk is loaded in memory or generated on disk.
#[unsafe(no_mangle)]
pub extern "C" fn ffi_fast_is_chunk_generated(
    world_msb: i64,
    world_lsb: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> i32 {
    let Some(world) = find_world_by_pair(world_msb, world_lsb) else {
        return 0;
    };
    i32::from(world.is_chunk_generated(chunk_x, chunk_z))
}

pub fn initialize_fast_path_callbacks(env: &mut jni::Env) -> anyhow::Result<()> {
    let args = [
        jni::objects::JValue::Long(ffi_fast_get_block_state_id as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_set_block_state_id as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_teleport_entity as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_set_entity_velocity as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_set_packet_interception as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_sync_entity_state as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_send_raw_packet as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_register_upcalls as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_load_chunk as *const () as i64),
        jni::objects::JValue::Long(ffi_fast_is_chunk_generated as *const () as i64),
    ];
    if let Err(e) = env.call_static_method(
        jni::jni_str!("org/patchbukkit/bridge/NativeFastPathFfi"),
        jni::jni_str!("init"),
        jni::jni_sig!("(JJJJJJJJJJ)V"),
        &args,
    ) {
        env.exception_describe();
        env.exception_clear();
        return Err(anyhow::anyhow!(
            "Failed to initialize NativeFastPathFfi: {e:?}"
        ));
    }
    Ok(())
}

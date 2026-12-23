#![allow(clippy::all)]
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use crate::{
    proto::patchbukkit::events::{
        CallEventRequest, CallEventResponse, FireEventResponse, RegisterEventRequest,
    },
    wit::{WitContext, WitEventPriority, WitEventType},
};

/// First handler ID allocated for PatchBukkit-bridged events
/// (distinct from `JOIN_GATE_HANDLER_ID = 1`).
pub const BRIDGE_EVENT_ID_BASE: u32 = 2;

#[derive(Default)]
struct EventRegistry {
    by_type: HashMap<u32, u32>,
    by_id: Vec<(WitEventType, bool)>,
}

/// Deduplicates Pumpkin event handler registrations by WIT `EventType` discriminant and maps
/// each allocated handler ID back to its `(WitEventType, blocking)` metadata for `handle_event`.
/// Because Java's `PatchBukkitEventFactory` dispatches each fired event across all enabled
/// plugins in Bukkit `EventPriority` order, each Pumpkin event type only needs to be
/// registered once globally.
static REGISTERED_WIT_EVENTS: LazyLock<RwLock<EventRegistry>> =
    LazyLock::new(|| RwLock::new(EventRegistry::default()));

pub(crate) fn lookup_registered_event(event_id: u32) -> Option<(WitEventType, bool)> {
    let idx = event_id.checked_sub(BRIDGE_EVENT_ID_BASE)? as usize;
    let reg = REGISTERED_WIT_EVENTS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.by_id.get(idx).copied()
}

pub fn ffi_native_bridge_call_event_impl(request: CallEventRequest) -> Option<CallEventResponse> {
    Some(CallEventResponse {
        response: Some(FireEventResponse {
            cancelled: false,
            data: request.event,
        }),
    })
}

pub(crate) fn register_wit_event(
    plugin_context: &WitContext,
    event_type: WitEventType,
    priority: WitEventPriority,
    blocking: bool,
) {
    let key = event_type as u32;
    let handler_id = {
        let mut reg = REGISTERED_WIT_EVENTS
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if reg.by_type.contains_key(&key) {
            return;
        }
        let id = BRIDGE_EVENT_ID_BASE + reg.by_id.len() as u32;
        reg.by_id.push((event_type, blocking));
        reg.by_type.insert(key, id);
        id
    };

    plugin_context.register_event(handler_id, event_type, priority, blocking);
}

macro_rules! register_bukkit_events {
    (
        $event_type:expr,
        $ctx:expr,
        $prio:expr,
        $blocking:expr;
        $( $($pattern:literal)|+ => [ $( $wit_event:ident ),+ $(,)? ] ),* $(,)?
    ) => {
        match $event_type {
            $(
                $($pattern)|+ => {
                    $(
                        register_wit_event($ctx, WitEventType::$wit_event, $prio, $blocking);
                    )+
                }
            )*
            "org.bukkit.event.server.RemoteServerCommandEvent" => {
                // RCON is not supported in modern Pumpkin
            }
            "org.bukkit.event.player.PlayerEvent"
            | "org.bukkit.event.entity.EntityEvent"
            | "org.bukkit.event.block.BlockEvent"
            | "org.bukkit.event.inventory.InventoryEvent"
            | "org.bukkit.event.server.ServerEvent"
            | "org.bukkit.event.world.WorldEvent"
            | "org.bukkit.event.weather.WeatherEvent"
            | "org.bukkit.event.vehicle.VehicleEvent"
            | "org.bukkit.event.hanging.HangingEvent"
            | "org.bukkit.event.raid.RaidEvent" => {
                tracing::info!("Registered Bukkit generic event category '{}'", $event_type);
            }
            name if name.starts_with("io.papermc.paper.event.")
                || name.starts_with("com.destroystokyo.paper.event.")
                || name.starts_with("org.spigotmc.event.") =>
            {
                tracing::info!("Registered Paper/Spigot event listener '{}'", $event_type);
            }
            _ => {
                tracing::warn!("Unknown or unhandled Bukkit event type '{}'", $event_type);
            }
        }
    };
}

pub fn ffi_native_bridge_register_event_impl(request: RegisterEventRequest) -> Option<()> {
    let context = crate::java::native_callbacks::CALLBACK_CONTEXT.get()?;
    let plugin_context = &context.plugin_context;

    let pumpkin_priority = match request.priority {
        0 => WitEventPriority::Lowest,
        1 => WitEventPriority::Low,
        2 => WitEventPriority::Normal,
        3 => WitEventPriority::High,
        4 => WitEventPriority::Highest,
        _ => WitEventPriority::Normal,
    };

    register_bukkit_events!(
        request.event_type.as_str(),
        plugin_context,
        pumpkin_priority,
        request.blocking;

        // World & Weather events
        "org.bukkit.event.world.AsyncStructureGenerateEvent" => [AsyncStructureGenerate],
        "org.bukkit.event.world.AsyncStructureSpawnEvent" => [AsyncStructureSpawn],
        "org.bukkit.event.world.ChunkEvent" => [
            ChunkLoad,
            ChunkPopulate,
            ChunkUnload,
        ],
        "org.bukkit.event.world.ChunkLoadEvent" => [
            ChunkLoad,
            ChunkSend,
        ],
        "org.bukkit.event.world.ChunkPopulateEvent" => [ChunkPopulate],
        "org.bukkit.event.world.ChunkUnloadEvent" => [ChunkUnload],
        "org.bukkit.event.world.EntitiesLoadEvent" => [EntitiesLoad],
        "org.bukkit.event.world.EntitiesUnloadEvent" => [EntitiesUnload],
        "org.bukkit.event.world.GenericGameEvent" => [GenericGame],
        "org.bukkit.event.weather.LightningStrikeEvent" => [LightningStrike],
        "org.bukkit.event.world.LootGenerateEvent" => [LootGenerate],
        "org.bukkit.event.world.PortalCreateEvent" => [PortalCreate],
        "org.bukkit.event.world.SpawnChangeEvent" => [SpawnChange],
        "org.bukkit.event.world.StructureGrowEvent" => [StructureGrow],
        "org.bukkit.event.world.TimeSkipEvent" => [TimeSkip],
        "org.bukkit.event.weather.WeatherChangeEvent" => [WeatherChange],
        "org.bukkit.event.weather.ThunderChangeEvent" => [WeatherChange, ThunderChange],
        "org.bukkit.event.world.WorldInitEvent" => [WorldInit],
        "org.bukkit.event.world.WorldLoadEvent" => [WorldLoad],
        "org.bukkit.event.world.WorldUnloadEvent" => [WorldUnload],
        "org.bukkit.event.world.WorldSaveEvent" => [WorldSave],

        // Server events
        "org.bukkit.event.server.ServerListPingEvent"
        | "com.destroystokyo.paper.event.server.PaperServerListPingEvent" => [ServerListPing],
        "org.bukkit.event.server.MapInitializeEvent" => [MapInitialize],
        "org.bukkit.event.server.PluginDisableEvent" => [PluginDisable],
        "org.bukkit.event.server.PluginEnableEvent" => [PluginEnable],
        "org.bukkit.event.server.BroadcastMessageEvent" => [ServerBroadcast],
        "org.bukkit.event.server.ServerCommandEvent" => [ServerCommand],
        "org.bukkit.event.server.ServerLoadEvent" => [ServerLoad],
        "com.destroystokyo.paper.event.server.ServerTickEndEvent" => [ServerTickEnd],
        "com.destroystokyo.paper.event.server.ServerTickStartEvent" => [ServerTickStart],
        "org.bukkit.event.server.ServiceRegisterEvent" => [ServiceRegister],
        "org.bukkit.event.server.ServiceUnregisterEvent" => [ServiceUnregister],
        "org.bukkit.event.server.TabCompleteEvent" => [TabComplete],

        // Vehicle events
        "org.bukkit.event.vehicle.VehicleBlockCollisionEvent" => [VehicleBlockCollision],
        "org.bukkit.event.vehicle.VehicleCollisionEvent" => [
            VehicleCollision,
            VehicleBlockCollision,
            VehicleEntityCollision,
        ],
        "org.bukkit.event.vehicle.VehicleCreateEvent" => [VehicleCreate],
        "org.bukkit.event.vehicle.VehicleDamageEvent" => [VehicleDamage],
        "org.bukkit.event.vehicle.VehicleDestroyEvent" => [VehicleDestroy],
        "org.bukkit.event.vehicle.VehicleEnterEvent" => [VehicleEnter],
        "org.bukkit.event.vehicle.VehicleEntityCollisionEvent" => [VehicleEntityCollision],
        "org.bukkit.event.vehicle.VehicleExitEvent" => [VehicleExit],
        "org.bukkit.event.vehicle.VehicleMoveEvent" => [VehicleMove],
        "org.bukkit.event.vehicle.VehicleUpdateEvent" => [VehicleUpdate],

        // Inventory events
        "org.bukkit.event.inventory.BrewEvent" => [Brew],
        "org.bukkit.event.inventory.BrewingStandFuelEvent" => [BrewingStandFuel],
        "org.bukkit.event.inventory.CraftItemEvent" => [CraftItem],
        "org.bukkit.event.inventory.FurnaceBurnEvent" => [FurnaceBurn],
        "org.bukkit.event.inventory.FurnaceExtractEvent" => [FurnaceExtract],
        "org.bukkit.event.inventory.FurnaceSmeltEvent" => [FurnaceSmelt],
        "org.bukkit.event.inventory.FurnaceStartSmeltEvent" => [FurnaceStartSmelt],
        "org.bukkit.event.inventory.HopperInventorySearchEvent" => [HopperInventorySearch],
        "org.bukkit.event.inventory.InventoryCreativeEvent" => [InventoryCreative],
        "org.bukkit.event.inventory.InventoryDragEvent" => [InventoryDrag],
        "org.bukkit.event.inventory.InventoryInteractEvent" => [
            InventoryInteract,
            InventoryClick,
            InventoryCreative,
            InventoryDrag,
            CraftItem,
            SmithItem,
        ],
        "org.bukkit.event.inventory.InventoryMoveItemEvent" => [InventoryMoveItem],
        "org.bukkit.event.inventory.InventoryOpenEvent" => [InventoryOpen],
        "org.bukkit.event.inventory.InventoryPickupItemEvent" => [InventoryPickupItem],
        "org.bukkit.event.inventory.PrepareAnvilEvent" => [PrepareAnvil],
        "org.bukkit.event.inventory.PrepareGrindstoneEvent" => [PrepareGrindstone],
        "org.bukkit.event.inventory.PrepareInventoryResultEvent" => [
            PrepareInventoryResult,
            PrepareAnvil,
            PrepareGrindstone,
            PrepareItemCraft,
            PrepareSmithing,
        ],
        "org.bukkit.event.inventory.PrepareItemCraftEvent" => [PrepareItemCraft],
        "org.bukkit.event.inventory.PrepareSmithingEvent" => [PrepareSmithing],
        "org.bukkit.event.inventory.SmithItemEvent" => [SmithItem],
        "org.bukkit.event.inventory.TradeSelectEvent" => [TradeSelect],
        "org.bukkit.event.inventory.InventoryCloseEvent" => [InventoryClose],
        "org.bukkit.event.inventory.InventoryClickEvent" => [
            InventoryClick,
            InventoryCreative,
            CraftItem,
            SmithItem,
        ],

        // Block events
        "org.bukkit.event.block.BellResonateEvent" => [BellResonate],
        "org.bukkit.event.block.BellRingEvent" => [BellRing],
        "org.bukkit.event.block.BlockBreakEvent" => [BlockBreak],
        "org.bukkit.event.block.BlockBrushEvent"
        | "io.papermc.paper.event.block.BlockBrushEvent" => [BlockBrush],
        "org.bukkit.event.block.BlockBurnEvent" => [BlockBurn],
        "org.bukkit.event.block.BlockCanBuildEvent" => [BlockCanBuild],
        "org.bukkit.event.block.BlockCookEvent" => [BlockCook],
        "org.bukkit.event.block.BlockDamageEvent" => [BlockDamage],
        "org.bukkit.event.block.BlockDamageAbortEvent" => [BlockDamageAbort],
        "org.bukkit.event.block.BlockDispenseEvent" => [
            BlockDispense,
            BlockDispenseArmor,
            BlockDispenseLoot,
        ],
        "org.bukkit.event.block.BlockDispenseArmorEvent" => [BlockDispenseArmor],
        "org.bukkit.event.block.BlockDispenseLootEvent" => [BlockDispenseLoot],
        "org.bukkit.event.block.BlockDropItemEvent" => [BlockDropItem],
        "org.bukkit.event.block.BlockExpEvent" => [
            BlockExp,
            BlockBreak,
            FurnaceExtract,
        ],
        "org.bukkit.event.block.BlockExplodeEvent" => [BlockExplode],
        "org.bukkit.event.block.BlockFadeEvent" => [BlockFade],
        "org.bukkit.event.block.BlockFertilizeEvent" => [BlockFertilize],
        "org.bukkit.event.block.BlockFormEvent" => [
            BlockForm,
            EntityBlockForm,
        ],
        "org.bukkit.event.block.BlockFromToEvent" => [BlockFromTo],
        "org.bukkit.event.block.BlockGrowEvent" => [
            BlockGrow,
            BlockSpread,
        ],
        "org.bukkit.event.block.BlockIgniteEvent" => [BlockIgnite],
        "org.bukkit.event.block.BlockMultiPlaceEvent" => [BlockMultiPlace],
        "org.bukkit.event.block.BlockPhysicsEvent" => [BlockPhysics],
        "org.bukkit.event.block.BlockPistonEvent" => [
            BlockPistonExtend,
            BlockPistonRetract,
        ],
        "org.bukkit.event.block.BlockPistonExtendEvent" => [BlockPistonExtend],
        "org.bukkit.event.block.BlockPistonRetractEvent" => [BlockPistonRetract],
        "org.bukkit.event.block.BlockPlaceEvent" => [
            BlockPlace,
            BlockMultiPlace,
        ],
        "org.bukkit.event.block.BlockReceiveGameEvent" => [BlockReceiveGame],
        "org.bukkit.event.block.BlockRedstoneEvent" => [BlockRedstone],
        "org.bukkit.event.block.BlockShearEntityEvent" => [BlockShearEntity],
        "org.bukkit.event.block.BlockSpreadEvent" => [BlockSpread],
        "org.bukkit.event.block.BrewingStartEvent" => [BrewingStart],
        "org.bukkit.event.block.CampfireStartEvent" => [CampfireStart],
        "org.bukkit.event.block.CauldronLevelChangeEvent" => [CauldronLevelChange],
        "org.bukkit.event.block.CrafterCraftEvent" => [CrafterCraft],
        "org.bukkit.event.block.EntityBlockFormEvent" => [EntityBlockForm],
        "org.bukkit.event.block.FluidLevelChangeEvent" => [FluidLevelChange],
        "org.bukkit.event.block.InventoryBlockStartEvent" => [InventoryBlockStart],
        "org.bukkit.event.block.LeavesDecayEvent" => [LeavesDecay],
        "org.bukkit.event.block.MoistureChangeEvent" => [MoistureChange],
        "org.bukkit.event.block.NotePlayEvent" => [NotePlay],
        "org.bukkit.event.block.SculkBloomEvent" => [SculkBloom],
        "org.bukkit.event.block.SignChangeEvent" => [SignChange],
        "org.bukkit.event.block.SpongeAbsorbEvent" => [SpongeAbsorb],
        "org.bukkit.event.block.TNTPrimeEvent" => [TntPrime],
        "org.bukkit.event.block.VaultDisplayItemEvent" => [VaultDisplayItem],

        // Player events
        "org.bukkit.event.player.AsyncPlayerChatEvent"
        | "io.papermc.paper.event.player.AsyncChatEvent"
        | "org.bukkit.event.player.PlayerChatEvent" => [
            PlayerChat,
            AsyncPlayerChat,
        ],
        "org.bukkit.event.player.AsyncPlayerPreLoginEvent"
        | "io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent" => [AsyncPlayerPreLogin],
        "org.bukkit.event.player.PlayerChangedMainHandEvent" => [PlayerChangedMainHand],
        "org.bukkit.event.player.PlayerEggThrowEvent" => [PlayerEggThrow],
        "org.bukkit.event.player.PlayerExpChangeEvent" => [PlayerExpChange],
        "org.bukkit.event.player.PlayerFishEvent" => [PlayerFish],
        "org.bukkit.event.player.PlayerItemHeldEvent" => [PlayerItemHeld],
        "org.bukkit.event.player.PlayerAdvancementDoneEvent" => [PlayerAdvancementDone],
        "org.bukkit.event.player.PlayerAnimationEvent"
        | "io.papermc.paper.event.player.PlayerArmSwingEvent" => [PlayerAnimation],
        "org.bukkit.event.player.PlayerArmorStandManipulateEvent" => [PlayerArmorStandManipulate],
        "org.bukkit.event.player.PlayerBedEnterEvent" => [PlayerBedEnter],
        "org.bukkit.event.player.PlayerBedLeaveEvent" => [PlayerBedLeave],
        "org.bukkit.event.player.PlayerBucketEvent" => [
            PlayerBucketEmpty,
            PlayerBucketFill,
        ],
        "org.bukkit.event.player.PlayerBucketEmptyEvent" => [PlayerBucketEmpty],
        "org.bukkit.event.player.PlayerBucketFillEvent" => [PlayerBucketFill],
        "org.bukkit.event.player.PlayerBucketEntityEvent" => [PlayerBucketEntity],
        "org.bukkit.event.player.PlayerChangedWorldEvent" => [
            PlayerChangedWorld,
            PlayerChangeWorld,
        ],
        "org.bukkit.event.player.PlayerChannelEvent" => [
            PlayerChannel,
            PlayerRegisterChannel,
            PlayerUnregisterChannel,
        ],
        "org.bukkit.event.player.PlayerCommandPreprocessEvent" => [PlayerCommandPreprocess],
        "org.bukkit.event.player.PlayerCommandSendEvent" => [PlayerCommandSend],
        "org.bukkit.event.player.PlayerCustomPayloadEvent" => [PlayerCustomPayload],
        "io.papermc.paper.event.player.PlayerCustomClickEvent" => [DialogClickAction],
        "org.bukkit.event.player.PlayerDropItemEvent" => [PlayerDropItem],
        "org.bukkit.event.player.PlayerEditBookEvent" => [PlayerEditBook],
        "com.destroystokyo.paper.event.player.PlayerElytraBoostEvent" => [PlayerElytraBoost],
        "org.bukkit.event.player.PlayerExpCooldownChangeEvent" => [PlayerExpCooldownChange],
        "org.bukkit.event.player.PlayerGameModeChangeEvent" => [PlayerGamemodeChange],
        "org.bukkit.event.player.PlayerHarvestBlockEvent" => [PlayerHarvestBlock],
        "org.bukkit.event.player.PlayerHideEntityEvent" => [PlayerHideEntity],
        "org.bukkit.event.player.PlayerInputEvent" => [PlayerInput],
        "org.bukkit.event.player.PlayerInteractAtEntityEvent" => [PlayerInteractAtEntity],
        "org.bukkit.event.player.PlayerInteractEntityEvent" => [
            PlayerInteractEntity,
            PlayerInteractAtEntity,
            PlayerArmorStandManipulate,
        ],
        "com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent" => [PlayerInteractUnknownEntity],
        "org.bukkit.event.player.PlayerInteractEvent" => [PlayerInteract],
        "org.bukkit.event.player.PlayerItemBreakEvent" => [PlayerItemBreak],
        "org.bukkit.event.player.PlayerItemConsumeEvent" => [PlayerItemConsume],
        "org.bukkit.event.player.PlayerItemDamageEvent" => [PlayerItemDamage],
        "org.bukkit.event.player.PlayerItemMendEvent" => [PlayerItemMend],
        "org.bukkit.event.player.PlayerJoinEvent" => [PlayerJoin],
        "org.bukkit.event.player.PlayerKickEvent" => [PlayerKick],
        "org.bukkit.event.entity.PlayerLeashEntityEvent" => [PlayerLeashEntity],
        "org.bukkit.event.player.PlayerQuitEvent" => [PlayerLeave],
        "org.bukkit.event.player.PlayerLevelChangeEvent" => [PlayerLevelChange],
        "org.bukkit.event.player.PlayerLinksSendEvent" => [PlayerLinksSend],
        "org.bukkit.event.player.PlayerLocaleChangeEvent" => [PlayerLocaleChange],
        "org.bukkit.event.player.PlayerLoginEvent" => [PlayerLogin],
        "org.bukkit.event.player.PlayerMoveEvent"
        | "com.destroystokyo.paper.event.player.PlayerJumpEvent" => [PlayerMove],
        "io.papermc.paper.event.player.PlayerNameEntityEvent" => [PlayerNameEntity],
        "io.papermc.paper.event.player.PlayerOpenSignEvent"
        | "org.bukkit.event.player.PlayerSignOpenEvent" => [PlayerOpenSign],
        "org.bukkit.event.player.PlayerPermissionCheckEvent" => [PlayerPermissionCheck],
        "org.bukkit.event.player.PlayerPickupArrowEvent" => [PlayerPickupArrow],
        "org.bukkit.event.player.PlayerPickupItemEvent"
        | "org.bukkit.event.player.PlayerAttemptPickupItemEvent" => [EntityPickupItem],
        "org.bukkit.event.player.PlayerPortalEvent" => [PlayerPortal],
        "org.bukkit.event.player.PlayerPreLoginEvent" => [PlayerPreLogin],
        "org.bukkit.event.player.PlayerRecipeBookClickEvent" => [PlayerRecipeBookClick],
        "org.bukkit.event.player.PlayerRecipeBookSettingsChangeEvent" => [PlayerRecipeBookSettingsChange],
        "org.bukkit.event.player.PlayerRecipeDiscoverEvent" => [PlayerRecipeDiscover],
        "org.bukkit.event.player.PlayerRegisterChannelEvent" => [PlayerRegisterChannel],
        "org.bukkit.event.player.PlayerResourcePackStatusEvent" => [PlayerResourcePackStatus],
        "org.bukkit.event.player.PlayerRespawnEvent" => [PlayerRespawn],
        "org.bukkit.event.player.PlayerRiptideEvent" => [PlayerRiptide],
        "org.bukkit.event.player.PlayerShearEntityEvent" => [PlayerShearEntity],
        "org.bukkit.event.player.PlayerShowEntityEvent" => [PlayerShowEntity],
        "org.bukkit.event.player.PlayerSpawnChangeEvent" => [PlayerSpawnChange],
        "org.spigotmc.event.player.PlayerSpawnLocationEvent" => [PlayerSpawnLocation],
        "org.bukkit.event.player.PlayerStatisticIncrementEvent" => [PlayerStatisticIncrement],
        "org.bukkit.event.player.PlayerSwapHandItemsEvent" => [PlayerSwapHands],
        "org.bukkit.event.player.PlayerTakeLecternBookEvent" => [PlayerTakeLecternBook],
        "org.bukkit.event.player.PlayerTeleportEvent" => [PlayerTeleport],
        "org.bukkit.event.player.PlayerToggleFlightEvent" => [PlayerToggleFlight],
        "org.bukkit.event.player.PlayerToggleSneakEvent" => [PlayerToggleSneak],
        "org.bukkit.event.player.PlayerToggleSprintEvent" => [PlayerToggleSprint],
        "org.bukkit.event.player.PlayerUnleashEntityEvent" => [PlayerUnleashEntity],
        "org.bukkit.event.player.PlayerUnregisterChannelEvent" => [PlayerUnregisterChannel],
        "org.bukkit.event.player.PlayerVelocityEvent" => [PlayerVelocity],

        // Hanging events
        "org.bukkit.event.hanging.HangingBreakEvent" => [
            HangingBreak,
            HangingBreakByEntity,
        ],
        "org.bukkit.event.hanging.HangingBreakByEntityEvent" => [HangingBreakByEntity],
        "org.bukkit.event.hanging.HangingPlaceEvent" => [HangingPlace],

        // Entity events
        "org.bukkit.event.entity.AreaEffectCloudApplyEvent" => [AreaEffectCloudApply],
        "org.bukkit.event.entity.ArrowBodyCountChangeEvent" => [ArrowBodyCountChange],
        "org.bukkit.event.entity.BatToggleSleepEvent" => [BatToggleSleep],
        "org.bukkit.event.entity.CreatureSpawnEvent" => [
            CreatureSpawn,
            SpawnerSpawn,
            TrialSpawnerSpawn,
        ],
        "org.bukkit.event.entity.CreeperPowerEvent" => [CreeperPower],
        "org.bukkit.event.entity.EnderDragonChangePhaseEvent" => [EnderDragonChangePhase],
        "org.bukkit.event.entity.EntityAirChangeEvent" => [EntityAirChange],
        "org.bukkit.event.entity.EntityBreakDoorEvent" => [EntityBreakDoor],
        "org.bukkit.event.entity.EntityBreedEvent" => [EntityBreed],
        "org.bukkit.event.entity.EntityChangeBlockEvent" => [EntityChangeBlock],
        "org.bukkit.event.entity.EntityCombustEvent" => [
            EntityCombust,
            EntityCombustByBlock,
            EntityCombustByEntity,
        ],
        "org.bukkit.event.entity.EntityCombustByBlockEvent" => [EntityCombustByBlock],
        "org.bukkit.event.entity.EntityCombustByEntityEvent" => [EntityCombustByEntity],
        "org.bukkit.event.entity.EntityDamageEvent" => [
            EntityDamage,
            EntityDamageByEntity,
            EntityDamageByBlock,
        ],
        "org.bukkit.event.entity.EntityDamageByBlockEvent" => [EntityDamageByBlock],
        "org.bukkit.event.entity.EntityDamageByEntityEvent" => [EntityDamageByEntity],
        "org.bukkit.event.entity.EntityDeathEvent" => [
            EntityDeath,
            PlayerDeath,
        ],
        "org.bukkit.event.entity.PlayerDeathEvent" => [PlayerDeath],
        "org.bukkit.event.entity.EntityDismountEvent" => [EntityDismount],
        "org.bukkit.event.entity.EntityDropItemEvent" => [EntityDropItem],
        "io.papermc.paper.event.entity.EntityDyeEvent" => [EntityDye],
        "org.bukkit.event.entity.EntityEnterBlockEvent" => [EntityEnterBlock],
        "org.bukkit.event.entity.EntityEnterLoveModeEvent" => [EntityEnterLoveMode],
        "org.bukkit.event.entity.EntityExhaustionEvent" => [EntityExhaustion],
        "org.bukkit.event.entity.EntityExplodeEvent" => [EntityExplode],
        "org.bukkit.event.entity.EntityInteractEvent" => [EntityInteract],
        "org.bukkit.event.entity.EntityKnockbackEvent"
        | "io.papermc.paper.event.entity.EntityKnockbackEvent" => [
            EntityKnockback,
            EntityKnockbackByEntity,
        ],
        "org.bukkit.event.entity.EntityKnockbackByEntityEvent"
        | "com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent" => [EntityKnockbackByEntity],
        "org.bukkit.event.entity.EntityMountEvent" => [EntityMount],
        "org.bukkit.event.entity.EntityPickupItemEvent" => [EntityPickupItem],
        "org.bukkit.event.entity.EntityPlaceEvent" => [EntityPlace],
        "org.bukkit.event.entity.EntityPortalEvent" => [EntityPortal],
        "org.bukkit.event.entity.EntityPortalEnterEvent" => [EntityPortalEnter],
        "org.bukkit.event.entity.EntityPortalExitEvent" => [EntityPortalExit],
        "org.bukkit.event.entity.EntityPoseChangeEvent" => [EntityPoseChange],
        "org.bukkit.event.entity.EntityPotionEffectEvent" => [EntityPotionEffect],
        "org.bukkit.event.entity.EntityRegainHealthEvent" => [EntityRegainHealth],
        "org.bukkit.event.entity.EntityRemoveEvent" => [EntityRemove],
        "org.bukkit.event.entity.EntityResurrectEvent" => [EntityResurrect],
        "org.bukkit.event.entity.EntityShootBowEvent" => [EntityShootBow],
        "org.bukkit.event.entity.EntitySpawnEvent" => [
            EntitySpawn,
            CreatureSpawn,
            ItemSpawn,
            SpawnerSpawn,
            TrialSpawnerSpawn,
            ProjectileLaunch,
        ],
        "org.bukkit.event.entity.EntitySpellCastEvent" => [EntitySpellCast],
        "org.bukkit.event.entity.EntityTameEvent" => [EntityTame],
        "org.bukkit.event.entity.EntityTargetEvent" => [
            EntityTarget,
            EntityTargetLivingEntity,
        ],
        "org.bukkit.event.entity.EntityTargetLivingEntityEvent" => [EntityTargetLivingEntity],
        "org.bukkit.event.entity.EntityTeleportEvent" => [EntityTeleport],
        "org.bukkit.event.entity.EntityToggleGlideEvent" => [EntityToggleGlide],
        "org.bukkit.event.entity.EntityToggleSitEvent" => [EntityToggleSit],
        "org.bukkit.event.entity.EntityToggleSwimEvent" => [EntityToggleSwim],
        "org.bukkit.event.entity.EntityTransformEvent" => [EntityTransform],
        "org.bukkit.event.entity.EntityUnleashEvent" => [EntityUnleash],
        "org.bukkit.event.entity.ExpBottleEvent" => [ExpBottle],
        "org.bukkit.event.entity.ExplosionPrimeEvent" => [ExplosionPrime],
        "org.bukkit.event.entity.FireworkExplodeEvent" => [FireworkExplode],
        "org.bukkit.event.entity.FoodLevelChangeEvent" => [FoodLevelChange],
        "org.bukkit.event.entity.HorseJumpEvent" => [HorseJump],
        "org.bukkit.event.entity.ItemDespawnEvent" => [ItemDespawn],
        "org.bukkit.event.entity.ItemMergeEvent" => [ItemMerge],
        "org.bukkit.event.entity.ItemSpawnEvent" => [ItemSpawn],
        "org.bukkit.event.entity.LingeringPotionSplashEvent" => [LingeringPotionSplash],
        "org.bukkit.event.entity.PigZapEvent" => [PigZap],
        "org.bukkit.event.entity.PigZombieAngerEvent" => [PigZombieAnger],
        "org.bukkit.event.entity.PiglinBarterEvent" => [PiglinBarter],
        "org.bukkit.event.entity.PotionSplashEvent" => [PotionSplash],
        "org.bukkit.event.entity.ProjectileHitEvent" => [ProjectileHit],
        "org.bukkit.event.entity.ProjectileLaunchEvent" => [ProjectileLaunch],
        "org.bukkit.event.entity.SheepDyeWoolEvent" => [SheepDyeWool],
        "org.bukkit.event.entity.SheepRegrowWoolEvent" => [SheepRegrowWool],
        "org.bukkit.event.entity.SlimeSplitEvent" => [SlimeSplit],
        "org.bukkit.event.entity.SpawnerSpawnEvent" => [SpawnerSpawn],
        "org.bukkit.event.entity.StriderTemperatureChangeEvent" => [StriderTemperatureChange],
        "org.bukkit.event.entity.TrialSpawnerSpawnEvent" => [TrialSpawnerSpawn],
        "org.bukkit.event.entity.VillagerAcquireTradeEvent" => [VillagerAcquireTrade],
        "org.bukkit.event.entity.VillagerCareerChangeEvent" => [VillagerCareerChange],
        "org.bukkit.event.entity.VillagerReplenishTradeEvent" => [VillagerReplenishTrade],
        "io.papermc.paper.event.entity.WardenAngerChangeEvent" => [WardenAngerChange],

        // Raid events
        "org.bukkit.event.raid.RaidFinishEvent" => [RaidFinish],
        "org.bukkit.event.raid.RaidSpawnWaveEvent" => [RaidSpawnWave],
        "org.bukkit.event.raid.RaidStopEvent" => [RaidStop],
        "org.bukkit.event.raid.RaidTriggerEvent" => [RaidTrigger],

        // Enchantment events
        "org.bukkit.event.enchantment.EnchantItemEvent" => [EnchantItem],
        "org.bukkit.event.enchantment.PrepareItemEnchantEvent" => [PrepareItemEnchant],
    );

    Some(())
}

#![allow(clippy::async_yields_async)]

use std::sync::{Arc, OnceLock, atomic::Ordering};

use tokio::sync::{mpsc, oneshot};

pub mod commands;
pub mod config;
pub mod directories;
pub mod events;
pub mod java;
pub mod proto;
pub mod wit;

use crate::{
    config::patchbukkit::PatchBukkitConfig,
    directories::{get_base_directory, setup_directories},
    java::{
        jvm::{commands::JvmCommand, worker::JvmWorker},
        resources::setup_resources,
    },
    wit::{WitContext, WitEventPriority, WitEventType},
};

/// Reserved WIT event handler ID for the pre-ready login gate (`block-joins-until-ready`).
pub const JOIN_GATE_HANDLER_ID: u32 = 1;

static PLUGIN_INSTANCE: OnceLock<PatchBukkitPlugin> = OnceLock::new();

pub fn init_plugin_instance() {
    let _ = PLUGIN_INSTANCE.get_or_init(PatchBukkitPlugin::new);
}

pub fn on_load_wit(context: WitContext) -> Result<(), String> {
    wit::init_wit_tracing();
    tracing::info!("Starting PatchBukkit");

    let plugin = PLUGIN_INSTANCE.get_or_init(PatchBukkitPlugin::new);
    let context = Arc::new(context);
    let server = Arc::new(context.get_server());

    let base = get_base_directory(&context)?;
    std::fs::create_dir_all(&base)
        .map_err(|e| format!("Failed to create PatchBukkit base directory: {e}"))?;

    let mut config_path = base;
    config_path.push("patchbukkit.config.toml");
    let config = PatchBukkitConfig::get_or_create(config_path)
        .map_err(|e| format!("Failed to setup PatchBukkit config: {e}"))?;

    if config.settings.block_joins_until_ready {
        context.register_event(
            JOIN_GATE_HANDLER_ID,
            WitEventType::PlayerLogin,
            WitEventPriority::Highest,
            true,
        );
    }

    // Setup directories
    let dirs = setup_directories(&context, &config.plugins.directory)?;

    // Manage embedded resources
    setup_resources(&dirs.jassets).map_err(|e| format!("Failed to setup resources: {e}"))?;

    let runtime_handle = plugin.runtime.handle().clone();
    let command_tx = plugin.command_tx.clone();
    let context_clone = Arc::clone(&context);
    let server_clone = Arc::clone(&server);

    // Run JVM initialization and Paper's native plugin bootstrap in a background task
    // on PatchBukkit's dedicated runtime so Pumpkin's main startup is never blocked.
    plugin.runtime.spawn(async move {
        tracing::info!("Initializing JVM and loading plugins via Paper in background...");

        let (tx, rx) = oneshot::channel();
        if let Err(e) = command_tx
            .send(JvmCommand::Initialize {
                jassets_path: dirs.jassets.clone(),
                paper_cache_path: dirs.paper.clone(),
                paper_runtime_path: dirs.paper_runtime.clone(),
                plugins_dir: dirs.plugins.clone(),
                respond_to: tx,
                context: Arc::clone(&context_clone),
                server: Arc::clone(&server_clone),
                runtime_handle,
                command_tx: command_tx.clone(),
                config,
            })
            .await
        {
            tracing::error!("Failed to send command to initialize JVM: {e}");
            return;
        }

        match rx.await {
            Ok(Ok(())) => {
                crate::events::handler::JVM_READY.store(true, Ordering::Release);

                use crate::java::native_callbacks::events::register_wit_event;

                // PacketReceivedEvent and PacketSentEvent are registered lazily when Java
                // enables packet interception via `ffi_fast_set_packet_interception(1)` so
                // normal gameplay avoids cross-ABI packet callbacks on every outbound packet.
                register_wit_event(
                    &context_clone,
                    WitEventType::ServerTickStart,
                    WitEventPriority::Normal,
                    false,
                );

                // Lifecycle & core bridge events that must always flow to the headless Paper
                // server even before any plugin explicitly registers a listener for them.
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerJoin,
                    WitEventPriority::Normal,
                    true,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerLeave,
                    WitEventPriority::Normal,
                    true,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerChangedWorld,
                    WitEventPriority::Normal,
                    false,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerCustomPayload,
                    WitEventPriority::Normal,
                    false,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerRegisterChannel,
                    WitEventPriority::Normal,
                    false,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerUnregisterChannel,
                    WitEventPriority::Normal,
                    false,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::PlayerPermissionCheck,
                    WitEventPriority::Normal,
                    true,
                );
                register_wit_event(
                    &context_clone,
                    WitEventType::InventoryClose,
                    WitEventPriority::Normal,
                    false,
                );

                // Players that joined before the Java plugins finished loading were sent the
                // command tree without any Bukkit commands. Resend it so they get commands and
                // suggestions without having to rejoin.
                context_clone.reload_commands_for_everyone();

                // Background watchdog that advances `CraftScheduler` only while a long
                // synchronous command holds Pumpkin's root guest admission permit across tick
                // boundaries.
                tokio::spawn(async {
                    let mut interval = tokio::time::interval(std::time::Duration::from_millis(50));
                    while crate::events::handler::JVM_READY.load(Ordering::Acquire) {
                        interval.tick().await;
                        crate::java::jvm::worker::tick_scheduler_if_command_stalled();
                    }
                });

                tracing::info!("PatchBukkit background initialization complete");
            }
            Ok(Err(e)) => tracing::error!("Failed to initialize JVM and plugins: {e:#}"),
            Err(e) => tracing::error!("Unable to receive response from JVM initialization: {e}"),
        }
    });

    tracing::info!("PatchBukkit loaded successfully");
    Ok(())
}

pub fn on_unload_wit(_context: WitContext) -> Result<(), String> {
    crate::events::handler::JVM_READY.store(false, Ordering::Release);
    let Some(plugin) = PLUGIN_INSTANCE.get() else {
        return Ok(());
    };

    {
        let (tx, rx) = oneshot::channel();
        plugin
            .command_tx
            .blocking_send(JvmCommand::DisableAllPlugins { respond_to: tx })
            .map_err(|e| format!("Failed to send command to disable all plugins: {e}"))?;
        rx.blocking_recv()
            .map_err(|e| format!("Unable to receive response from disable all plugins: {e}"))?
            .map_err(|e| format!("Failed to disable all plugins: {e}"))?;
    }

    {
        let (tx, rx) = oneshot::channel();
        plugin
            .command_tx
            .blocking_send(JvmCommand::Shutdown { respond_to: tx })
            .map_err(|e| format!("Failed to send command to shutdown: {e}"))?;
        rx.blocking_recv()
            .map_err(|e| format!("Unable to receive response from shutdown: {e}"))?
            .map_err(|e| format!("Failed to shutdown: {e}"))?;
    }

    Ok(())
}

pub struct PatchBukkitPlugin {
    pub command_tx: mpsc::Sender<JvmCommand>,
    pub runtime: Arc<tokio::runtime::Runtime>,
}

impl PatchBukkitPlugin {
    #[must_use]
    pub fn new() -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("patchbukkit-worker")
                .enable_all()
                .build()
                .expect("Failed to create PatchBukkit Tokio runtime"),
        );

        let (tx, rx) = mpsc::channel(4096);

        std::thread::Builder::new()
            .name("patchbukkit-jvm-worker".to_string())
            .spawn(move || {
                JvmWorker::new(rx).attach_thread();
            })
            .unwrap();
        Self {
            command_tx: tx,
            runtime,
        }
    }
}

impl Default for PatchBukkitPlugin {
    fn default() -> Self {
        Self::new()
    }
}

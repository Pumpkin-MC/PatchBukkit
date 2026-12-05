mod common;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use common::bot::BotClient;
use common::harness::{
    TestServerHarness, ipc_trigger_console_command, stage_patchbukkit_plugin,
    wait_for_patchbukkit_ready,
};
use pumpkin::{PumpkinServer, data::VanillaData, plugin::loader::PluginLoader};
use pumpkin_config::{AdvancedConfiguration, BasicConfiguration, TelemetryConfig};
use pumpkin_wasm_host::WasmPluginLoader;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_live_player_and_pumpkin_state_coverage() {
    let _ = pumpkin::LOGGER_IMPL.set(None);
    let _ = tracing_subscriber::fmt()
        .with_ansi_sanitization(false)
        .try_init();

    let temp_dir = tempfile::tempdir().expect("Failed to create tempdir");
    let prev_dir = std::env::current_dir().expect("Failed to get current dir");
    let test_plugins_dir = TestServerHarness::resolve_test_plugins_dir(&prev_dir);
    std::env::set_current_dir(temp_dir.path()).expect("Failed to set current dir");

    let plugins_dir = stage_patchbukkit_plugin(
        temp_dir.path(),
        &prev_dir,
        &test_plugins_dir,
        &["patchbukkit-test-plugin.jar"],
    );
    assert!(
        plugins_dir.join("patchbukkit-test-plugin.jar").exists(),
        "patchbukkit-test-plugin.jar must be built and staged"
    );

    let basic_config = BasicConfiguration {
        default_level_name: "world".to_string(),
        ..Default::default()
    };

    let mut advanced_config = AdvancedConfiguration::default();
    advanced_config.networking.java.enabled = true;
    advanced_config.networking.java.address = "127.0.0.1:0".parse().unwrap();
    advanced_config.networking.java.online_mode = false;
    advanced_config.networking.java.encryption = false;
    advanced_config.networking.bedrock.enabled = false;
    advanced_config.commands.use_console = false;

    let wasm_loader = Arc::new(WasmPluginLoader::new(false));
    let native_wit_loader = Arc::new(wasm_loader.native_wit_loader());
    let plugin_loaders: Vec<Arc<dyn PluginLoader>> = vec![wasm_loader, native_wit_loader];

    let vanilla_data = VanillaData::load();
    let telemetry_config = TelemetryConfig::default();
    let pumpkin_server = Arc::new(
        PumpkinServer::new(
            basic_config,
            advanced_config,
            telemetry_config,
            vanilla_data,
            plugin_loaders,
            false,
        )
        .await
        .expect("Failed to create PumpkinServer"),
    );

    let server_addr = pumpkin_server
        .tcp_listener
        .as_ref()
        .expect("TCP listener should be bound")
        .local_addr()
        .expect("Should have local address");

    pumpkin_server.init_plugins().await;
    wait_for_patchbukkit_ready(&pumpkin_server).await;

    // Start Pumpkin network accept loop
    let server_run = pumpkin_server.clone();
    let server_task = tokio::spawn(async move {
        server_run.start().await;
    });
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Connect a real Minecraft bot player
    let bot = BotClient::connect(server_addr, "CoverageBot")
        .await
        .expect("Failed to connect CoverageBot");
    bot.wait_for_play(Duration::from_secs(30))
        .await
        .expect("CoverageBot should reach Play state");
    tokio::time::sleep(Duration::from_millis(500)).await;

    let pumpkin_player = pumpkin_server
        .server
        .get_all_players()
        .into_iter()
        .find(|p| p.gameprofile.name == "CoverageBot")
        .expect("CoverageBot must exist in Pumpkin server");

    // Run the live PLAYER_BRIDGE conformance suite via Bukkit
    let res = ipc_trigger_console_command(&pumpkin_server, "pbtest player_bridge").await;
    assert!(res.is_ok(), "pbtest player_bridge command failed: {res:?}");

    let results_path = plugins_dir
        .join("PatchBukkitTest")
        .join("pbtest-results.txt");
    assert!(
        results_path.exists(),
        "pbtest-results.txt must be generated at {results_path:?}"
    );
    let report = fs::read_to_string(&results_path).expect("Failed to read pbtest-results.txt");
    println!("=== LIVE PLAYER BRIDGE REPORT ===\n{report}");

    let header = report.lines().next().unwrap_or_default();
    let total: usize = header
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("total=").and_then(|v| v.parse().ok()))
        .expect("Missing total=");
    let failed: usize = header
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("failed=").and_then(|v| v.parse().ok()))
        .expect("Missing failed=");
    assert!(total >= 5, "Expected at least 5 live player bridge tests");
    assert_eq!(
        failed, 0,
        "Live player bridge suite had {failed} failure(s):\n{report}"
    );

    // Directly verify Pumpkin's Rust-side state reflects Bukkit mutations!
    {
        let ec_items = pumpkin_player
            .ender_chest_inventory
            .items
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            ec_items[0].item.registry_key, "diamond",
            "Pumpkin's native ender_chest_inventory slot 0 must contain diamond set via Bukkit"
        );
        assert_eq!(
            ec_items[0].item_count, 5,
            "Pumpkin's native ender_chest_inventory slot 0 must have count 5"
        );
    }

    assert_eq!(
        pumpkin_player.hunger_manager.level.load(),
        14,
        "Pumpkin's native hunger_manager must reflect player.setFoodLevel(14)"
    );

    // Clean shutdown
    drop(bot);
    server_task.abort();
    pumpkin_server
        .server
        .plugin_manager
        .unload_all_plugins()
        .await
        .expect("Failed to unload PatchBukkit");
    let _ = std::env::set_current_dir(&prev_dir);
}

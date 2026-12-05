use patchbukkit::proto::patchbukkit::{
    common::Uuid as ProtoUuid,
    events::{
        AsyncPlayerPreLoginEvent, Event as ProtoEvent, FireEventResponse, PlayerJoinEvent,
        PlayerLeaveEvent, PlayerLoginEvent, event::Data as EventData,
    },
};
use prost::Message as _;
use pumpkin::{PumpkinServer, data::VanillaData, plugin::loader::PluginLoader};
use pumpkin_config::{AdvancedConfiguration, BasicConfiguration};
use pumpkin_wasm_host::WasmPluginLoader;
use std::{
    fs,
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Once},
    time::Duration,
};
use uuid::Uuid;

const HARNESS_IPC_SENDER: &str = "patchbukkit-test-harness";
const PATCHBUKKIT_PLUGIN_NAME: &str = "patchbukkit";

static CLEANUP_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static ATEXIT_INIT: Once = Once::new();

#[cfg(unix)]
unsafe extern "C" {
    fn atexit(cb: extern "C" fn()) -> std::os::raw::c_int;
}

extern "C" fn cleanup_temp_dirs_on_exit() {
    let _ = std::env::set_current_dir("/tmp");
    if let Ok(mut dirs) = CLEANUP_DIRS.lock() {
        for dir in dirs.drain(..) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

fn register_temp_dir_cleanup(path: PathBuf) {
    #[cfg(unix)]
    ATEXIT_INIT.call_once(|| unsafe {
        let _ = atexit(cleanup_temp_dirs_on_exit);
    });
    if let Ok(mut dirs) = CLEANUP_DIRS.lock() {
        dirs.push(path);
    }
}

pub fn find_patchbukkit_cdylib(prev_dir: &Path) -> PathBuf {
    let lib_name = if cfg!(target_os = "macos") {
        "libpatchbukkit.dylib"
    } else if cfg!(target_os = "windows") {
        "patchbukkit.dll"
    } else {
        "libpatchbukkit.so"
    };
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest_dir.join("target/debug").join(lib_name),
        manifest_dir.join("target/release").join(lib_name),
        prev_dir.join("target/debug").join(lib_name),
        prev_dir.join("rust/target/debug").join(lib_name),
    ];
    for candidate in candidates {
        if candidate.exists() {
            return candidate;
        }
    }
    panic!(
        "Built PatchBukkit native-wit cdylib ({lib_name}) not found; run `cargo build --lib` first"
    );
}

pub fn stage_patchbukkit_plugin(
    temp_root: &Path,
    prev_dir: &Path,
    test_plugins_dir: &Path,
    plugin_jars: &[&str],
) -> PathBuf {
    let plugins_root = temp_root.join("plugins");
    let data_base = plugins_root.join("data").join("patchbukkit");
    let pb_plugins_dir = data_base.join("patchbukkit-plugins");
    let paper_cache_link = data_base.join("cache").join("paper");
    let jassets_dir = data_base.join("jassets");

    fs::create_dir_all(&pb_plugins_dir).expect("Failed to create patchbukkit-plugins dir");
    fs::create_dir_all(paper_cache_link.parent().unwrap()).expect("Failed to create cache dir");
    fs::create_dir_all(&jassets_dir).expect("Failed to create jassets dir");

    let cdylib_src = find_patchbukkit_cdylib(prev_dir);
    let cdylib_dest = plugins_root.join(cdylib_src.file_name().unwrap());
    fs::copy(&cdylib_src, &cdylib_dest).unwrap_or_else(|e| {
        panic!("Failed to copy PatchBukkit cdylib from {cdylib_src:?} to {cdylib_dest:?}: {e}")
    });

    // Copy locally built patchbukkit.jar if present so Java changes are always picked up
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let jar_candidates = [
        manifest_dir.join("../java/patchbukkit/build/libs/patchbukkit.jar"),
        prev_dir.join("java/patchbukkit/build/libs/patchbukkit.jar"),
    ];
    for cand in jar_candidates {
        if cand.exists() {
            let _ = fs::copy(&cand, jassets_dir.join("patchbukkit.jar"));
            break;
        }
    }

    // Share the patched Paper cache across integration test processes
    let shared_paper_cache = test_plugins_dir.join("paper-cache");
    let _ = fs::create_dir_all(&shared_paper_cache);
    let _ = fs::remove_dir_all(&paper_cache_link);
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(&shared_paper_cache, &paper_cache_link);

    for &jar_name in plugin_jars {
        let src = if jar_name == "patchbukkit-test-plugin.jar" {
            let direct = manifest_dir
                .join("../java/patchbukkit-test-plugin/build/libs/patchbukkit-test-plugin.jar");
            if direct.exists() {
                direct
            } else {
                test_plugins_dir.join(jar_name)
            }
        } else {
            test_plugins_dir.join(jar_name)
        };

        if src.exists() {
            fs::copy(&src, pb_plugins_dir.join(jar_name))
                .unwrap_or_else(|e| panic!("Failed to copy {jar_name}: {e}"));
            println!("Copied {jar_name} to plugins directory: {pb_plugins_dir:?}");
        } else {
            println!("WARN: Plugin {jar_name} not found at {src:?}, skipping");
        }
    }

    pb_plugins_dir
}

pub async fn ipc_is_ready(server: &PumpkinServer) -> bool {
    matches!(
        server
            .server
            .plugin_manager
            .send_message(HARNESS_IPC_SENDER, PATCHBUKKIT_PLUGIN_NAME, &[0])
            .await,
        Ok(Ok(bytes)) if bytes.first() == Some(&1)
    )
}

pub async fn ipc_trigger_console_command(
    server: &PumpkinServer,
    full_command: &str,
) -> Result<(), String> {
    let mut payload = Vec::with_capacity(2 + full_command.len());
    payload.push(2);
    payload.push(0); // Console
    payload.extend_from_slice(full_command.as_bytes());
    match server
        .server
        .plugin_manager
        .send_message(HARNESS_IPC_SENDER, PATCHBUKKIT_PLUGIN_NAME, &payload)
        .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e),
        Err(()) => Err("PatchBukkit plugin not loaded for IPC".to_string()),
    }
}

pub async fn ipc_trigger_player_command(
    server: &PumpkinServer,
    player_uuid: Uuid,
    name: &str,
    is_op: bool,
    full_command: &str,
) -> Result<(), String> {
    let uuid_str = player_uuid.to_string();
    let mut payload = Vec::with_capacity(16 + uuid_str.len() + name.len() + full_command.len());
    payload.push(2);
    payload.push(1); // Player
    payload.extend_from_slice(&(uuid_str.len() as u16).to_be_bytes());
    payload.extend_from_slice(uuid_str.as_bytes());
    payload.extend_from_slice(&(name.len() as u16).to_be_bytes());
    payload.extend_from_slice(name.as_bytes());
    payload.push(u8::from(is_op));
    payload.extend_from_slice(full_command.as_bytes());
    match server
        .server
        .plugin_manager
        .send_message(HARNESS_IPC_SENDER, PATCHBUKKIT_PLUGIN_NAME, &payload)
        .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e),
        Err(()) => Err("PatchBukkit plugin not loaded for IPC".to_string()),
    }
}

#[allow(dead_code)]
pub async fn ipc_tab_complete(server: &PumpkinServer, input: &str) -> Result<Vec<String>, String> {
    let mut payload = Vec::with_capacity(1 + input.len());
    payload.push(3);
    payload.extend_from_slice(input.as_bytes());
    match server
        .server
        .plugin_manager
        .send_message(HARNESS_IPC_SENDER, PATCHBUKKIT_PLUGIN_NAME, &payload)
        .await
    {
        Ok(Ok(bytes)) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Ok(Err(e)) => Err(e),
        Err(()) => Err("PatchBukkit plugin not loaded for IPC".to_string()),
    }
}

pub async fn ipc_fire_event(
    server: &PumpkinServer,
    plugin_name: &str,
    data: EventData,
) -> FireEventResponse {
    let proto_bytes = ProtoEvent { data: Some(data) }.encode_to_vec();
    let mut payload = Vec::with_capacity(5 + plugin_name.len() + proto_bytes.len());
    payload.push(1);
    payload.extend_from_slice(&(plugin_name.len() as u32).to_be_bytes());
    payload.extend_from_slice(plugin_name.as_bytes());
    payload.extend_from_slice(&proto_bytes);
    let resp_bytes = server
        .server
        .plugin_manager
        .send_message(HARNESS_IPC_SENDER, PATCHBUKKIT_PLUGIN_NAME, &payload)
        .await
        .expect("PatchBukkit plugin should be loaded for FireEvent IPC")
        .expect("FireEvent IPC should succeed");
    FireEventResponse::decode(resp_bytes.as_slice()).expect("Failed to decode FireEventResponse")
}

pub async fn wait_for_patchbukkit_ready(server: &PumpkinServer) {
    let mut initialized = false;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if !ipc_is_ready(server).await {
            continue;
        }
        if ipc_trigger_console_command(server, "version").await.is_ok() {
            initialized = true;
            break;
        }
    }
    assert!(
        initialized,
        "PatchBukkit JVM should be initialized and ready"
    );
}

#[allow(dead_code)]
pub struct SharedTestServer {
    runtime: tokio::runtime::Runtime,
    harness: TestServerHarness,
    test_lock: Mutex<()>,
}

#[allow(dead_code)]
impl SharedTestServer {
    pub fn boot(plugin_jars: &[&str]) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("Failed to create shared Tokio runtime");
        let harness = runtime.block_on(TestServerHarness::boot(plugin_jars));
        Self {
            runtime,
            harness,
            test_lock: Mutex::new(()),
        }
    }

    pub fn run<'a, F, Fut>(&'a self, f: F)
    where
        F: FnOnce(&'a TestServerHarness) -> Fut,
        Fut: Future<Output = ()> + 'a,
    {
        let _guard = self.test_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.runtime.block_on(f(&self.harness));
    }
}

#[allow(dead_code)]
pub struct TestServerHarness {
    pub temp_dir: tempfile::TempDir,
    pub prev_dir: PathBuf,
    pub pumpkin_server: PumpkinServer,
    pub test_plugins_dir: PathBuf,
    pub plugins_dir: PathBuf,
}

#[allow(dead_code)]
impl TestServerHarness {
    pub fn resolve_test_plugins_dir(base_dir: &Path) -> PathBuf {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let from_manifest = manifest_dir.join("../java/patchbukkit/build/test-plugins");
        if from_manifest.exists() {
            return from_manifest;
        }
        if base_dir.join("java").exists() {
            base_dir
                .join("java")
                .join("patchbukkit")
                .join("build")
                .join("test-plugins")
        } else if let Some(parent) = base_dir.parent() {
            parent
                .join("java")
                .join("patchbukkit")
                .join("build")
                .join("test-plugins")
        } else {
            PathBuf::from("java/patchbukkit/build/test-plugins")
        }
    }

    pub async fn boot(plugin_jars: &[&str]) -> Self {
        let _ = tracing_subscriber::fmt().try_init();
        let temp_dir = tempfile::tempdir().expect("Failed to create tempdir");
        register_temp_dir_cleanup(temp_dir.path().to_path_buf());
        let prev_dir = std::env::current_dir().expect("Failed to get current dir");
        let test_plugins_dir = Self::resolve_test_plugins_dir(&prev_dir);
        std::env::set_current_dir(temp_dir.path()).expect("Failed to set current dir");

        let plugins_dir =
            stage_patchbukkit_plugin(temp_dir.path(), &prev_dir, &test_plugins_dir, plugin_jars);

        let basic_config = BasicConfiguration {
            default_level_name: "world".to_string(),
            ..Default::default()
        };

        let mut advanced_config = AdvancedConfiguration::default();
        advanced_config.networking.java.enabled = false;
        advanced_config.networking.bedrock.enabled = false;

        let wasm_loader = Arc::new(WasmPluginLoader::new(false));
        let native_wit_loader = Arc::new(wasm_loader.native_wit_loader());
        let plugin_loaders: Vec<Arc<dyn PluginLoader>> = vec![wasm_loader, native_wit_loader];

        let vanilla_data = VanillaData::load();
        let telemetry_config = pumpkin_config::TelemetryConfig::default();
        let pumpkin_server = PumpkinServer::new(
            basic_config,
            advanced_config,
            telemetry_config,
            vanilla_data,
            plugin_loaders,
            false,
        )
        .await
        .expect("Failed to create PumpkinServer");

        pumpkin_server.init_plugins().await;
        wait_for_patchbukkit_ready(&pumpkin_server).await;

        Self {
            temp_dir,
            prev_dir,
            pumpkin_server,
            test_plugins_dir,
            plugins_dir,
        }
    }

    pub fn has_plugin(&self, jar_name: &str) -> bool {
        self.plugins_dir.join(jar_name).exists() || self.test_plugins_dir.join(jar_name).exists()
    }

    pub async fn run_console_command(&self, full_command: &str) {
        let res = ipc_trigger_console_command(&self.pumpkin_server, full_command).await;
        assert!(
            res.is_ok(),
            "Console command '{full_command}' failed: {res:?}"
        );
    }

    pub async fn run_player_command(&self, player_uuid: Uuid, full_command: &str) {
        let res = ipc_trigger_player_command(
            &self.pumpkin_server,
            player_uuid,
            "Player",
            true,
            full_command,
        )
        .await;
        assert!(
            res.is_ok(),
            "Player command '{full_command}' failed: {res:?}"
        );
    }

    pub async fn fire_event(&self, plugin_name: &str, data: EventData) -> FireEventResponse {
        ipc_fire_event(&self.pumpkin_server, plugin_name, data).await
    }

    /// Simulates a full player login & join sequence (`AsyncPlayerPreLoginEvent` ->
    /// `PlayerLoginEvent` -> `PlayerJoinEvent`) across all enabled plugins.
    pub async fn simulate_player_join(&self, uuid: Uuid, name: &str, entity_id: i32) {
        let pre_login = self
            .fire_event(
                "",
                EventData::AsyncPlayerPreLogin(AsyncPlayerPreLoginEvent {
                    player_uuid: Some(ProtoUuid {
                        value: uuid.to_string(),
                    }),
                    player_name: name.to_string(),
                    ip_address: "127.0.0.1".to_string(),
                    kick_message: String::new(),
                }),
            )
            .await;
        assert!(
            !pre_login.cancelled,
            "AsyncPlayerPreLoginEvent should not be cancelled for {name}"
        );

        let login = self
            .fire_event(
                "",
                EventData::PlayerLogin(PlayerLoginEvent {
                    player_uuid: Some(ProtoUuid {
                        value: uuid.to_string(),
                    }),
                    kick_message: String::new(),
                    ip_address: "127.0.0.1".to_string(),
                    hostname: "localhost".to_string(),
                }),
            )
            .await;
        assert!(
            !login.cancelled,
            "PlayerLoginEvent should not be cancelled for {name}"
        );

        let join = self
            .fire_event(
                "",
                EventData::PlayerJoin(PlayerJoinEvent {
                    player_uuid: Some(ProtoUuid {
                        value: uuid.to_string(),
                    }),
                    join_message: format!("{name} joined the game"),
                    entity_id,
                    clear_join_message: false,
                }),
            )
            .await;
        assert!(
            !join.cancelled,
            "PlayerJoinEvent should not be cancelled for {name}"
        );
    }

    pub async fn simulate_player_quit(&self, uuid: Uuid, name: &str) {
        let quit = self
            .fire_event(
                "",
                EventData::PlayerLeave(PlayerLeaveEvent {
                    player_uuid: Some(ProtoUuid {
                        value: uuid.to_string(),
                    }),
                    leave_message: format!("{name} left the game"),
                    clear_leave_message: false,
                }),
            )
            .await;
        assert!(
            !quit.cancelled,
            "PlayerLeaveEvent should not be cancelled for {name}"
        );
    }

    pub async fn shutdown(self) {
        self.pumpkin_server
            .server
            .plugin_manager
            .unload_all_plugins()
            .await
            .expect("Failed to unload PatchBukkit");
        let _ = std::env::set_current_dir(&self.prev_dir);
    }
}

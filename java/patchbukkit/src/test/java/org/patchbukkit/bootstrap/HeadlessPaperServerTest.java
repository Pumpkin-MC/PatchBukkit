package org.patchbukkit.bootstrap;

import static org.junit.jupiter.api.Assertions.*;

import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.server.dedicated.DedicatedServer;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.persistence.PersistentDataType;
import org.junit.jupiter.api.AfterAll;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import org.patchbukkit.network.VirtualChannelManager;

/**
 * Phase 1 exit criteria: the real Paper server boots headlessly and the real
 * CraftBukkit / NMS data layer works without a running server.
 *
 * <p>Runs in its own JVM (see build.gradle.kts, forkEvery = 1) because the boot must
 * happen before anything initializes the fallback registries.
 */
public class HeadlessPaperServerTest {

    @TempDir
    static Path root;

    static DedicatedServer server;
    static Object bukkitServerAfterBoot;
    public static final java.util.List<String> PLUGIN_LIFECYCLE_LOG =
        new java.util.concurrent.CopyOnWriteArrayList<>();

    public static class StartupWorldAndServerListener implements org.bukkit.event.Listener {
        @org.bukkit.event.EventHandler
        public void onWorldInit(org.bukkit.event.world.WorldInitEvent event) {
            PLUGIN_LIFECYCLE_LOG.add("worldInit:" + event.getWorld().getName());
        }

        @org.bukkit.event.EventHandler
        public void onWorldLoad(org.bukkit.event.world.WorldLoadEvent event) {
            PLUGIN_LIFECYCLE_LOG.add("worldLoad:" + event.getWorld().getName());
        }

        @org.bukkit.event.EventHandler
        public void onServerLoad(org.bukkit.event.server.ServerLoadEvent event) {
            PLUGIN_LIFECYCLE_LOG.add("serverLoad:" + event.getType().name());
        }
    }

    public static void recordPluginOnLoad(org.bukkit.plugin.java.JavaPlugin plugin) {
        PLUGIN_LIFECYCLE_LOG.add("load:" + plugin.getName());
    }

    public static void recordPluginOnEnable(org.bukkit.plugin.java.JavaPlugin plugin) {
        PLUGIN_LIFECYCLE_LOG.add("enable:" + plugin.getName() + ":worlds=" + Bukkit.getWorlds().size());
        if ("ZzCore".equals(plugin.getName())) {
            Bukkit.getPluginManager().registerEvents(new StartupWorldAndServerListener(), plugin);
        }
    }

    public static void recordPluginOnDisable(org.bukkit.plugin.java.JavaPlugin plugin) {
        PLUGIN_LIFECYCLE_LOG.add("disable:" + plugin.getName() + ":stopping=" + Bukkit.isStopping());
    }

    private static void writePluginJar(
        Path jarPath,
        String descriptorName,
        String descriptorContent,
        String mainClassName
    ) throws Exception {
        String classEntryName = mainClassName.replace('.', '/') + ".class";
        byte[] classBytes = new net.bytebuddy.ByteBuddy()
            .subclass(org.bukkit.plugin.java.JavaPlugin.class)
            .name(mainClassName)
            .method(net.bytebuddy.matcher.ElementMatchers.named("onLoad"))
            .intercept(net.bytebuddy.implementation.MethodCall.invoke(
                HeadlessPaperServerTest.class.getMethod("recordPluginOnLoad", org.bukkit.plugin.java.JavaPlugin.class)
            ).withThis())
            .method(net.bytebuddy.matcher.ElementMatchers.named("onEnable"))
            .intercept(net.bytebuddy.implementation.MethodCall.invoke(
                HeadlessPaperServerTest.class.getMethod("recordPluginOnEnable", org.bukkit.plugin.java.JavaPlugin.class)
            ).withThis())
            .method(net.bytebuddy.matcher.ElementMatchers.named("onDisable"))
            .intercept(net.bytebuddy.implementation.MethodCall.invoke(
                HeadlessPaperServerTest.class.getMethod("recordPluginOnDisable", org.bukkit.plugin.java.JavaPlugin.class)
            ).withThis())
            .make()
            .getBytes();

        try (var jos = new java.util.jar.JarOutputStream(Files.newOutputStream(jarPath))) {
            jos.putNextEntry(new java.util.jar.JarEntry(descriptorName));
            jos.write(descriptorContent.getBytes(java.nio.charset.StandardCharsets.UTF_8));
            jos.closeEntry();

            jos.putNextEntry(new java.util.jar.JarEntry(classEntryName));
            jos.write(classBytes);
            jos.closeEntry();
        }
    }

    // Runs last: disabling the plugins ends the shared server's plugin lifecycle.
    @AfterAll
    static void pluginsSeeServerStoppingWhenDisabled() {
        assertTrue(HeadlessPaperServer.disablePlugins(), "disablePlugins()");
        assertTrue(PLUGIN_LIFECYCLE_LOG.contains("disable:ZzCore:stopping=true"),
            "Bukkit.isStopping() must be true in onDisable during shutdown: " + PLUGIN_LIFECYCLE_LOG);
    }

    @BeforeAll
    static void boot() throws Exception {
        Path pluginsDir = root.resolve("plugins");
        Files.createDirectories(pluginsDir);

        // Intentionally name the JARs in reverse alphabetical order relative to their dependency graph:
        // AaLeaf -> depends on MmMiddle & ZzCore (POSTWORLD)
        // MmMiddle -> depends on ZzCore, loads BEFORE AaLeaf (POSTWORLD, paper-plugin.yml)
        // ZzCore -> root dependency (STARTUP, plugin.yml)
        writePluginJar(
            pluginsDir.resolve("aa-leaf.jar"),
            "plugin.yml",
            String.join("\n",
                "name: AaLeaf",
                "version: '1.0.0'",
                "main: testplugins.AaLeafPlugin",
                "api-version: '1.21'",
                "load: POSTWORLD",
                "depend:",
                "  - ZzCore",
                "softdepend:",
                "  - MmMiddle"
            ),
            "testplugins.AaLeafPlugin"
        );
        writePluginJar(
            pluginsDir.resolve("mm-middle.jar"),
            "paper-plugin.yml",
            String.join("\n",
                "name: MmMiddle",
                "version: '1.0.0'",
                "main: testplugins.MmMiddlePlugin",
                "api-version: '1.21'",
                "load: POSTWORLD",
                "dependencies:",
                "  server:",
                "    ZzCore:",
                "      load: BEFORE",
                "      required: true",
                "    AaLeaf:",
                "      load: AFTER",
                "      required: false"
            ),
            "testplugins.MmMiddlePlugin"
        );
        writePluginJar(
            pluginsDir.resolve("zz-core.jar"),
            "plugin.yml",
            String.join("\n",
                "name: ZzCore",
                "version: '1.0.0'",
                "main: testplugins.ZzCorePlugin",
                "api-version: '1.21'",
                "load: STARTUP"
            ),
            "testplugins.ZzCorePlugin"
        );

        server = HeadlessPaperServer.boot(root);
        bukkitServerAfterBoot = Bukkit.getServer();
    }

    @Test
    void bootCreatesRealCraftServer() {
        assertNotNull(server);
        assertInstanceOf(CraftServer.class, server.server);
        assertSame(server.server, bukkitServerAfterBoot, "CraftServer registers itself with Bukkit");
        assertSame(server, server.server.getServer());
        assertNotNull(server.getPlayerList());
        assertEquals("26.3-R0.1-SNAPSHOT", Bukkit.getBukkitVersion());
        assertEquals("26.3", Bukkit.getMinecraftVersion());
        assertEquals("26.3", server.getServerVersion());
        assertTrue(Bukkit.getVersion().contains("26.3"), "Version string must contain 26.3");
    }

    @Test
    void packetProcessorTreatsPatchBukkitPrimaryThreadAsSameThread() throws Exception {
        // Packet handlers run inline only when PacketProcessor.isSameThread() holds; otherwise
        // they requeue themselves. On PatchBukkit's primary thread (not the thread Paper booted
        // on) a requeued packet would be requeued again by processQueuedPackets, forever.
        boolean[] result = new boolean[2];
        Thread previousMain = HeadlessPaperServer.getMainThread();
        Thread thread = new Thread(() -> {
            Boolean prev = HeadlessPaperServer.enterPrimaryThread();
            try {
                result[0] = server.packetProcessor().isSameThread();
            } finally {
                HeadlessPaperServer.restoreThreadState(prev);
            }
            prev = HeadlessPaperServer.enterAsyncThread();
            try {
                result[1] = server.packetProcessor().isSameThread();
            } finally {
                HeadlessPaperServer.restoreThreadState(prev);
            }
        }, "PatchBukkit-test-primary");
        try {
            thread.start();
            thread.join();
        } finally {
            HeadlessPaperServer.setMainThread(previousMain);
        }
        assertTrue(result[0], "PatchBukkit's primary thread must count as the packet processor's thread");
        assertFalse(result[1], "An async thread must not count as the packet processor's thread");
    }

    @Test
    void allPaperFilesStayInsideRoot() {
        for (String file : new String[] {"server.properties", "bukkit.yml", "commands.yml", "spigot.yml", "config"}) {
            assertTrue(Files.exists(root.resolve(file)), file + " should be created under the PatchBukkit root");
        }
    }

    @Test
    void datapackRegistriesAreLoaded() {
        // Enchantments are a datapack (dynamic) registry: only present with a full WorldLoader boot.
        assertTrue(CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.ENCHANTMENT).size() > 0);
        assertNotNull(Registry.ENCHANTMENT.get(NamespacedKey.minecraft("sharpness")));
        assertNotNull(Registry.BIOME.get(NamespacedKey.minecraft("plains")));
    }

    @Test
    void itemStacksRoundTripThroughNms() {
        ItemStack sword = new ItemStack(Material.DIAMOND_SWORD);
        sword.addEnchantment(Enchantment.SHARPNESS, 3);

        net.minecraft.world.item.ItemStack nms = CraftItemStack.asNMSCopy(sword);
        assertEquals(net.minecraft.world.item.Items.DIAMOND_SWORD, nms.getItem());
        assertTrue(nms.isEnchanted());

        ItemStack back = CraftItemStack.asBukkitCopy(nms);
        assertEquals(3, back.getEnchantmentLevel(Enchantment.SHARPNESS));
    }

    @Test
    void adventureComponentsConvertToVanilla() {
        assertEquals("hello pumpkin", PaperAdventure.asVanilla(Component.text("hello pumpkin")).getString());
    }

    @Test
    void packetsEncodeWithRealCodecs() {
        RegistryFriendlyByteBuf buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), server.registryAccess());
        ClientboundSystemChatPacket packet =
            new ClientboundSystemChatPacket(net.minecraft.network.chat.Component.literal("hi"), false);
        ClientboundSystemChatPacket.STREAM_CODEC.encode(buf, packet);
        assertTrue(buf.readableBytes() > 0);

        ClientboundSystemChatPacket decoded = ClientboundSystemChatPacket.STREAM_CODEC.decode(buf);
        assertEquals("hi", decoded.content().getString());
    }

    @Test
    void craftServerAndRegistriesWork() {
        assertSame(server.server, Bukkit.getServer(), "Bukkit.getServer() should be the real CraftServer");
        assertSame(server, HeadlessPaperServer.get());
        assertNotNull(Bukkit.createBlockData("minecraft:chest[facing=north]"));
        assertNotNull(org.bukkit.Sound.ENTITY_EXPERIENCE_ORB_PICKUP);
        assertNotNull(org.bukkit.damage.DamageType.ARROW);
    }

    @Test
    void shadowOverworldIsLoaded() {
        assertNotNull(server.getLevel(net.minecraft.world.level.Level.OVERWORLD), "Shadow overworld must exist in MinecraftServer");
        assertNotNull(server.server.getWorld("world"), "Shadow overworld must be registered in CraftServer");
        assertNotNull(server.server.getScoreboardManager(), "CraftServer scoreboard manager must be initialized");
    }

    @Test
    void worldBlockAndChunkAccessWorksWithoutBlocking() {
        org.bukkit.World world = server.server.getWorld("world");
        assertNotNull(world, "Overworld must be found");

        // Chunk access
        assertTrue(world.isChunkLoaded(0, 0), "Chunk (0, 0) should be considered loaded");
        org.bukkit.Chunk chunk = world.getChunkAt(0, 0);
        assertNotNull(chunk, "Chunk (0, 0) should be returned non-blocking");
        assertEquals(0, chunk.getX());
        assertEquals(0, chunk.getZ());

        // Block access via CraftBlock
        org.bukkit.block.Block block = world.getBlockAt(0, 64, 0);
        assertNotNull(block, "Block should be returned");
        assertEquals(org.bukkit.Material.AIR, block.getType(), "Default block state should be air without FFI");
        assertNotNull(block.getBlockData(), "BlockData should not be null");

        // NMS Level block queries
        net.minecraft.server.level.ServerLevel level = server.getLevel(net.minecraft.world.level.Level.OVERWORLD);
        assertNotNull(level);
        net.minecraft.world.level.block.state.BlockState state = level.getBlockState(new net.minecraft.core.BlockPos(0, 64, 0));
        assertNotNull(state);
        assertTrue(state.isAir());

        // Paper's non-blocking chunk lookups (used by plugins that read NMS chunks) see the same bridged chunk
        net.minecraft.server.level.ServerChunkCache chunkSource = level.getChunkSource();
        assertNotNull(chunkSource.getChunkAtIfLoadedImmediately(0, 0), "getChunkAtIfLoadedImmediately");
        assertNotNull(chunkSource.getChunkAtIfCachedImmediately(0, 0), "getChunkAtIfCachedImmediately");
        assertNotNull(chunkSource.getChunkAtImmediately(0, 0), "getChunkAtImmediately");
        // ...without marking an untouched chunk as loaded
        assertNotNull(chunkSource.getChunkAtIfLoadedImmediately(4000, 4000));
        assertFalse(world.isChunkLoaded(4000, 4000), "an immediate lookup must not mark the chunk loaded");

        // Test setBlock does not throw
        assertDoesNotThrow(() -> level.setBlock(new net.minecraft.core.BlockPos(0, 64, 0), net.minecraft.world.level.block.Blocks.STONE.defaultBlockState(), 3, 512));
    }

    @Test
    void entitySpawnAndLookupWorks() {
        org.bukkit.World world = server.server.getWorld("world");
        assertNotNull(world, "Overworld must exist");

        org.bukkit.Location loc = new org.bukkit.Location(world, 10.5, 64.0, 10.5);
        org.bukkit.entity.Entity pig = world.spawnEntity(loc, org.bukkit.entity.EntityType.PIG);
        assertNotNull(pig, "Spawned entity must not be null");
        assertEquals(org.bukkit.entity.EntityType.PIG, pig.getType());
        assertTrue(pig.isValid(), "Spawned entity must be valid");

        // Lookup by UUID
        org.bukkit.entity.Entity foundByUuid = world.getEntity(pig.getUniqueId());
        assertNotNull(foundByUuid, "Entity must be found by UUID");
        assertEquals(pig.getUniqueId(), foundByUuid.getUniqueId());

        // CraftWorld.getEntities()
        java.util.Collection<org.bukkit.entity.Entity> entities = world.getEntities();
        assertTrue(entities.stream().anyMatch(e -> e.getUniqueId().equals(pig.getUniqueId())), "Entity list must contain spawned entity");

        // Real CraftBukkit / NMS cast verification
        assertInstanceOf(org.bukkit.craftbukkit.entity.CraftEntity.class, pig);
        org.bukkit.craftbukkit.entity.CraftEntity craftEntity = (org.bukkit.craftbukkit.entity.CraftEntity) pig;
        net.minecraft.world.entity.Entity nms = craftEntity.getHandle();
        assertNotNull(nms);
        assertInstanceOf(net.minecraft.world.entity.animal.pig.Pig.class, nms);

        // NMS ServerLevel entity lookup
        net.minecraft.server.level.ServerLevel level = server.getLevel(net.minecraft.world.level.Level.OVERWORLD);
        assertNotNull(level);
        net.minecraft.world.entity.Entity nmsFound = level.getEntity(pig.getUniqueId());
        assertNotNull(nmsFound, "NMS entity must be found in ServerLevel");
        assertSame(nms, nmsFound);
    }

    private static org.bukkit.plugin.Plugin createMockPlugin(String name) {
        return (org.bukkit.plugin.Plugin) java.lang.reflect.Proxy.newProxyInstance(
            org.bukkit.plugin.Plugin.class.getClassLoader(),
            new Class<?>[]{org.bukkit.plugin.Plugin.class},
            (proxy, method, args) -> {
                if (method.getName().equals("getName")) return name;
                if (method.getName().equals("isEnabled")) return true;
                if (method.getName().equals("getPluginMeta")) {
                    return (io.papermc.paper.plugin.configuration.PluginMeta) java.lang.reflect.Proxy.newProxyInstance(
                        io.papermc.paper.plugin.configuration.PluginMeta.class.getClassLoader(),
                        new Class<?>[]{io.papermc.paper.plugin.configuration.PluginMeta.class},
                        (p, m, a) -> {
                            if (m.getName().equals("getName")) return name;
                            if (m.getName().equals("getDisplayName")) return name;
                            if (m.getName().equals("getVersion")) return "1.0";
                            if (m.getName().equals("getMainClass")) return name;
                            if (m.getName().equals("getAPIVersion")) return "1.21";
                            if (m.getReturnType().equals(String.class)) return "";
                            if (m.getReturnType().equals(java.util.List.class)) return java.util.List.of();
                            if (m.getReturnType().equals(java.util.Set.class)) return java.util.Set.of();
                            if (m.getReturnType().equals(java.util.Map.class)) return java.util.Map.of();
                            if (m.getReturnType().equals(boolean.class)) return false;
                            if (m.getReturnType().equals(int.class)) return 0;
                            return null;
                        }
                    );
                }
                if (method.getName().equals("getLogger")) return java.util.logging.Logger.getLogger(name);
                if (method.getName().equals("getServer")) return server.server;
                if (method.getReturnType().equals(boolean.class)) return false;
                if (method.getReturnType().equals(int.class)) return 0;
                return null;
            }
        );
    }

    @Test
    void schedulerBridgeExecutesTasks() throws Exception {
        org.bukkit.plugin.Plugin plugin = createMockPlugin("SchedulerTestPlugin");
        org.bukkit.craftbukkit.scheduler.CraftScheduler scheduler =
            (org.bukkit.craftbukkit.scheduler.CraftScheduler) server.server.getScheduler();
        assertNotNull(scheduler);

        // 1. Sync task execution on heartbeat
        java.util.concurrent.atomic.AtomicBoolean taskRan = new java.util.concurrent.atomic.AtomicBoolean(false);
        scheduler.runTask(plugin, () -> taskRan.set(true));
        assertFalse(taskRan.get(), "Task should not run before heartbeat");
        SchedulerBridge.heartbeat();
        assertTrue(taskRan.get(), "Task must run after heartbeat");

        // 2. Delayed task execution
        java.util.concurrent.atomic.AtomicInteger delayedRuns = new java.util.concurrent.atomic.AtomicInteger(0);
        scheduler.runTaskLater(plugin, delayedRuns::incrementAndGet, 2);
        SchedulerBridge.heartbeat(); // tick 1
        assertEquals(0, delayedRuns.get(), "Task should not run at delay - 1");
        SchedulerBridge.heartbeat(); // tick 2
        assertEquals(1, delayedRuns.get(), "Task should run at scheduled tick");

        // 3. Repeating task
        java.util.concurrent.atomic.AtomicInteger repeatingRuns = new java.util.concurrent.atomic.AtomicInteger(0);
        org.bukkit.scheduler.BukkitTask repeatingTask = scheduler.runTaskTimer(plugin, repeatingRuns::incrementAndGet, 0, 1);
        SchedulerBridge.heartbeat();
        assertEquals(1, repeatingRuns.get());
        SchedulerBridge.heartbeat();
        assertEquals(2, repeatingRuns.get());
        repeatingTask.cancel();
        SchedulerBridge.heartbeat();
        assertEquals(2, repeatingRuns.get(), "Task should not run after cancellation");

        // 4. Async task execution
        java.util.concurrent.CountDownLatch latch = new java.util.concurrent.CountDownLatch(1);
        java.util.concurrent.atomic.AtomicReference<Thread> asyncThread = new java.util.concurrent.atomic.AtomicReference<>();
        scheduler.runTaskAsynchronously(plugin, () -> {
            asyncThread.set(Thread.currentThread());
            latch.countDown();
        });
        SchedulerBridge.heartbeat();
        assertTrue(latch.await(2, java.util.concurrent.TimeUnit.SECONDS), "Async task must execute");
        assertNotEquals(Thread.currentThread(), asyncThread.get(), "Async task must execute on separate worker thread");
    }

    @Test
    void heartbeatTicksPaperGlobalRegionScheduler() {
        // Stops the fallback ticker (waiting out a running heartbeat), so only the heartbeats below run.
        SchedulerBridge.onServerTick();
        org.bukkit.plugin.Plugin plugin = createMockPlugin("GlobalSchedulerTestPlugin");
        java.util.concurrent.atomic.AtomicInteger runs = new java.util.concurrent.atomic.AtomicInteger();
        org.bukkit.Bukkit.getGlobalRegionScheduler().run(plugin, task -> runs.incrementAndGet());
        org.bukkit.Bukkit.getGlobalRegionScheduler().runDelayed(plugin, task -> runs.incrementAndGet(), 2);
        SchedulerBridge.heartbeat();
        assertEquals(1, runs.get(), "GlobalRegionScheduler.run() task must run on the next heartbeat");
        SchedulerBridge.heartbeat();
        SchedulerBridge.heartbeat();
        assertEquals(2, runs.get(), "GlobalRegionScheduler.runDelayed() task must run after its delay");
    }

    @Test
    void commandBridgeAndDispatchWorks() {
        java.util.concurrent.atomic.AtomicBoolean cmdExecuted = new java.util.concurrent.atomic.AtomicBoolean(false);
        org.bukkit.command.Command testCmd = new org.bukkit.command.Command("phase5test") {
            @Override
            public boolean execute(org.bukkit.command.CommandSender sender, String commandLabel, String[] args) {
                cmdExecuted.set(true);
                return true;
            }

            @Override
            public java.util.List<String> tabComplete(org.bukkit.command.CommandSender sender, String alias, String[] args) {
                return java.util.List.of("candidate1", "candidate2");
            }
        };

        server.server.getCommandMap().register("phase5plugin", testCmd);

        // Direct CommandMap dispatch without leading slash
        assertTrue(
            server.server.getCommandMap().dispatch(server.server.getConsoleSender(), "phase5test"),
            "CommandMap.dispatch without leading slash must succeed"
        );
        cmdExecuted.set(false);

        // Dispatch via CommandBridge.dispatchRaw
        boolean executed = CommandBridge.dispatchRaw(null, "Console", true, "phase5test");
        assertTrue(executed, "Command dispatch must succeed");
        assertTrue(cmdExecuted.get(), "Command execute callback must be invoked");

        // Tab completion via CommandBridge.tabCompleteRaw
        String[] completions = CommandBridge.tabCompleteRaw(
            null, "Console", true, "phase5test can", "world", 0, 64, 0
        );
        assertNotNull(completions);
        assertTrue(completions.length > 0, "Tab completion must return candidates");
        assertEquals("candidate1", completions[0]);
    }

    @Test
    void playerCommandPreprocessAndDirectRegistrationWorks() {
        org.bukkit.plugin.Plugin plugin = createMockPlugin("InterceptionPlugin");
        java.util.concurrent.atomic.AtomicBoolean intercepted = new java.util.concurrent.atomic.AtomicBoolean(false);

        org.bukkit.event.Listener interceptorListener = new org.bukkit.event.Listener() {};
        server.server.getPluginManager().registerEvents(interceptorListener, plugin);
        server.server.getPluginManager().registerEvent(
            org.bukkit.event.player.PlayerCommandPreprocessEvent.class,
            interceptorListener,
            org.bukkit.event.EventPriority.NORMAL,
            (l, event) -> {
                if (event instanceof org.bukkit.event.player.PlayerCommandPreprocessEvent e) {
                    if (e.getMessage().equals("/polar") || e.getMessage().startsWith("/polar ")) {
                        intercepted.set(true);
                        e.setCancelled(true);
                    }
                }
            },
            plugin
        );

        java.util.UUID uuid = java.util.UUID.randomUUID();
        VirtualChannelManager.registerPlayer(uuid.toString(), "PolarTester", true, 789);
        org.bukkit.entity.Player player = Bukkit.getPlayer(uuid);
        assertNotNull(player);

        // 1. Dispatching via dispatchRaw triggers PlayerCommandPreprocessEvent and honors cancellation
        boolean handled = CommandBridge.dispatchRaw(uuid.toString(), "PolarTester", true, "/polar help");
        assertTrue(handled, "Cancelled PlayerCommandPreprocessEvent must return true as handled");
        assertTrue(intercepted.get(), "PlayerCommandPreprocessEvent listener must intercept /polar command");

        // 2. Direct registration into knownCommands (how dynamic command plugins / Polar subcommands register)
        java.util.concurrent.atomic.AtomicBoolean directExecuted = new java.util.concurrent.atomic.AtomicBoolean(false);
        org.bukkit.command.Command directCmd = new org.bukkit.command.Command("polargui") {
            @Override
            public boolean execute(org.bukkit.command.CommandSender sender, String label, String[] args) {
                directExecuted.set(true);
                return true;
            }
        };
        server.server.getCommandMap().getKnownCommands().put("polargui", directCmd);
        assertTrue(server.server.getCommandMap().getKnownCommands().containsKey("polargui"));

        boolean directHandled = CommandBridge.dispatchRaw(uuid.toString(), "PolarTester", true, "polargui");
        assertTrue(directHandled, "Directly registered command must dispatch successfully");
        assertTrue(directExecuted.get(), "Directly registered command execute callback must be invoked");
    }

    public static class TestEventListener implements org.bukkit.event.Listener {
        final java.util.concurrent.atomic.AtomicBoolean tickReceived = new java.util.concurrent.atomic.AtomicBoolean(false);

        @org.bukkit.event.EventHandler
        public void onTick(com.destroystokyo.paper.event.server.ServerTickStartEvent event) {
            tickReceived.set(true);
        }
    }

    @Test
    void eventBridgeAndDispatchWorks() {
        org.bukkit.plugin.Plugin plugin = createMockPlugin("EventTestPlugin");
        TestEventListener listener = new TestEventListener();
        server.server.getPluginManager().registerEvents(listener, plugin);

        patchbukkit.events.Event protoEvent = patchbukkit.events.Event.newBuilder()
            .setServerTickStart(patchbukkit.events.ServerTickStartEvent.newBuilder().setTick(42).build())
            .build();

        byte[] resp = org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(
            protoEvent.toByteArray(), "EventTestPlugin"
        );
        assertNotNull(resp);
        assertTrue(listener.tickReceived.get(), "Registered listener must receive ServerTickStartEvent");
    }

    @Test
    void playerJoinEventUsesAuthenticCraftPlayer() {
        java.util.UUID uuid = java.util.UUID.randomUUID();

        // 1. AsyncPlayerPreLoginEvent fires first and must not prematurely create a "Player" ServerPlayer
        //    or throw "may only be triggered asynchronously" when dispatched via PluginManager.callEvent.
        patchbukkit.events.Event protoPreLogin = patchbukkit.events.Event.newBuilder()
            .setAsyncPlayerPreLogin(
                patchbukkit.events.AsyncPlayerPreLoginEvent.newBuilder()
                    .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()).build())
                    .setPlayerName("TestGrimPlayer")
                    .setIpAddress("127.0.0.1")
                    .build()
            )
            .build();
        org.bukkit.event.Event preLoginEvent = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(protoPreLogin);
        assertInstanceOf(org.bukkit.event.player.AsyncPlayerPreLoginEvent.class, preLoginEvent);
        assertDoesNotThrow(() -> Bukkit.getPluginManager().callEvent(preLoginEvent));

        // 2. PlayerLogin / PlayerJoin registers the player with their real username and entity ID
        VirtualChannelManager.registerPlayer(uuid.toString(), "TestGrimPlayer", true, 123);

        patchbukkit.events.Event protoJoin = patchbukkit.events.Event.newBuilder()
            .setPlayerJoin(
                patchbukkit.events.PlayerJoinEvent.newBuilder()
                    .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()).build())
                    .setEntityId(123)
                    .setJoinMessage("")
                    .build()
            )
            .build();

        org.bukkit.event.Event created = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(protoJoin);
        assertInstanceOf(org.bukkit.event.player.PlayerJoinEvent.class, created);
        org.bukkit.event.player.PlayerJoinEvent joinEvent = (org.bukkit.event.player.PlayerJoinEvent) created;
        assertInstanceOf(
            org.bukkit.craftbukkit.entity.CraftPlayer.class,
            joinEvent.getPlayer(),
            "PlayerJoinEvent player must be org.bukkit.craftbukkit.entity.CraftPlayer"
        );
        org.bukkit.craftbukkit.entity.CraftPlayer cp = (org.bukkit.craftbukkit.entity.CraftPlayer) joinEvent.getPlayer();
        assertEquals("TestGrimPlayer", cp.getName());
        assertEquals(123, cp.getEntityId());
        assertNotNull(cp.getHandle().connection);
        assertNotNull(cp.getHandle().connection.connection);
        assertNotNull(cp.getHandle().connection.connection.channel);
    }

    public static class PaperChatTestListener implements org.bukkit.event.Listener {
        final java.util.concurrent.atomic.AtomicReference<String> receivedMsg =
            new java.util.concurrent.atomic.AtomicReference<>();

        @org.bukkit.event.EventHandler
        public void onPaperChat(io.papermc.paper.event.player.AsyncChatEvent event) {
            receivedMsg.set(
                net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText()
                    .serialize(event.message())
            );
            event.message(Component.text("ModifiedByPaperChat"));
        }
    }

    @Test
    void playerInventoryWorldBridgeAndPaperChatWork() throws Exception {
        java.util.UUID uuid = java.util.UUID.randomUUID();
        VirtualChannelManager.registerPlayer(uuid.toString(), "BridgeTestPlayer", false, 456);
        org.bukkit.entity.Player player = Bukkit.getPlayer(uuid);
        assertNotNull(player, "Registered player must be found via Bukkit.getPlayer");

        // 1. PlayerBridge state operations
        player.setHealth(15.0);
        assertEquals(15.0, player.getHealth(), 0.01);
        player.setFoodLevel(14);
        assertEquals(14, player.getFoodLevel());
        player.setSaturation(3.5f);
        assertEquals(3.5f, player.getSaturation(), 0.01f);
        player.setLevel(7);
        assertEquals(7, player.getLevel());
        player.setAllowFlight(true);
        assertTrue(player.getAllowFlight());
        player.setFlying(true);
        assertTrue(player.isFlying());
        player.setSneaking(true);
        assertTrue(player.isSneaking());
        player.setSprinting(true);
        assertTrue(player.isSprinting());
        player.setGameMode(org.bukkit.GameMode.CREATIVE);
        assertEquals(org.bukkit.GameMode.CREATIVE, player.getGameMode());

        // 2. InventoryBridge operations
        org.bukkit.inventory.PlayerInventory inv = player.getInventory();
        assertNotNull(inv);
        inv.clear();
        inv.setHeldItemSlot(2);
        assertEquals(2, inv.getHeldItemSlot());
        inv.setItemInMainHand(new ItemStack(Material.DIAMOND_PICKAXE, 1));
        assertEquals(Material.DIAMOND_PICKAXE, inv.getItemInMainHand().getType());
        assertEquals(Material.DIAMOND_PICKAXE, inv.getItem(2).getType());
        inv.setItemInOffHand(new ItemStack(Material.SHIELD, 1));
        assertEquals(Material.SHIELD, inv.getItemInOffHand().getType());
        inv.setHelmet(new ItemStack(Material.DIAMOND_HELMET, 1));
        assertEquals(Material.DIAMOND_HELMET, inv.getHelmet().getType());

        // 3. WorldBridge metadata, gamerules, PvP & WorldBorder operations
        org.bukkit.World world = server.server.getWorld("world");
        assertNotNull(world);
        world.setTime(6000L);
        assertEquals(6000L, world.getTime());
        world.setStorm(true);
        assertTrue(world.hasStorm());
        world.setStorm(false);
        assertFalse(world.hasStorm());
        world.setDifficulty(org.bukkit.Difficulty.HARD);
        assertEquals(org.bukkit.Difficulty.HARD, world.getDifficulty());
        world.setPVP(true);
        assertTrue(world.getPVP());
        world.setGameRule(org.bukkit.GameRule.KEEP_INVENTORY, true);
        assertEquals(Boolean.TRUE, world.getGameRuleValue(org.bukkit.GameRule.KEEP_INVENTORY));
        org.bukkit.WorldBorder border = world.getWorldBorder();
        assertNotNull(border);
        border.setCenter(10.0, 20.0);
        border.setSize(500.0);
        assertEquals(500.0, border.getSize(), 0.01);

        // 4. ServerBridge operations
        server.server.setMotd("PatchBukkit Test MOTD");
        assertEquals("PatchBukkit Test MOTD", server.server.getMotd());
        server.server.setMaxPlayers(42);
        assertEquals(42, server.server.getMaxPlayers());
        server.server.setIdleTimeout(15);
        assertEquals(15, server.server.getIdleTimeout());
        org.bukkit.ServerTickManager tickManager = server.server.getServerTickManager();
        assertNotNull(tickManager);
        tickManager.setTickRate(20.0f);
        assertEquals(20.0f, tickManager.getTickRate(), 0.01f);

        // 5. PlayerBridge UI / cooldown / sound / particle helpers
        player.setDisplayName("CustomBridgeName");
        assertEquals("CustomBridgeName", player.getDisplayName());
        player.setPlayerListName("CustomTabName");
        assertEquals("CustomTabName", player.getPlayerListName());
        player.setPlayerListHeaderFooter("Header", "Footer");
        player.sendTitle("Title", "Subtitle", 10, 40, 10);
        player.sendActionBar(Component.text("ActionBar"));
        player.setCooldown(Material.ENDER_PEARL, 20);
        assertTrue(player.getCooldown(Material.ENDER_PEARL) >= 0);

        // 6. Rich ItemStack metadata round-trip (damage, customName, lore, enchantments, unbreakable, customData/PDC, components)
        ItemStack richSword = new ItemStack(Material.DIAMOND_SWORD, 1);
        ItemMeta swordMeta = richSword.getItemMeta();
        assertNotNull(swordMeta);
        ((org.bukkit.inventory.meta.Damageable) swordMeta).setDamage(42);
        swordMeta.setDisplayName("Excalibur");
        swordMeta.setLore(List.of("Line 1", "Line 2"));
        swordMeta.setUnbreakable(true);
        swordMeta.addEnchant(Enchantment.SHARPNESS, 5, true);
        swordMeta.setCustomModelData(4242);
        swordMeta.setEnchantmentGlintOverride(true);
        NamespacedKey pdcKey = new NamespacedKey("testplugin", "custom_id");
        swordMeta.getPersistentDataContainer().set(pdcKey, PersistentDataType.STRING, "sword_tag_123");
        richSword.setItemMeta(swordMeta);

        net.minecraft.world.item.ItemStack nmsSword = org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(richSword);
        patchbukkit.itemstack.ItemStack protoSword = InventoryBridge.nmsToProto(nmsSword);
        assertEquals(42, protoSword.getDamage());
        assertEquals("Excalibur", protoSword.getCustomName());
        assertEquals(List.of("Line 1", "Line 2"), protoSword.getLoreList());
        assertTrue(protoSword.getUnbreakable());
        assertEquals(5, protoSword.getEnchantmentsOrDefault("minecraft:sharpness", 0));
        assertFalse(protoSword.getCustomData().isEmpty());
        assertFalse(protoSword.getItemNbt().isEmpty());

        net.minecraft.world.item.ItemStack restoredNms = InventoryBridge.protoToNms(protoSword);
        ItemStack restoredBukkit = org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitMirror(restoredNms);
        ItemMeta restoredMeta = restoredBukkit.getItemMeta();
        assertNotNull(restoredMeta);
        assertEquals(42, ((org.bukkit.inventory.meta.Damageable) restoredMeta).getDamage());
        assertEquals("Excalibur", restoredMeta.getDisplayName());
        assertEquals(List.of("Line 1", "Line 2"), restoredMeta.getLore());
        assertTrue(restoredMeta.isUnbreakable());
        assertEquals(5, restoredMeta.getEnchantLevel(Enchantment.SHARPNESS));
        assertEquals(4242, restoredMeta.getCustomModelData());
        assertEquals(Boolean.TRUE, restoredMeta.getEnchantmentGlintOverride());
        assertEquals("sword_tag_123", restoredMeta.getPersistentDataContainer().get(pdcKey, PersistentDataType.STRING));

        // 7. Dual Paper AsyncChatEvent + Bukkit AsyncPlayerChatEvent dispatch
        org.bukkit.plugin.Plugin plugin = createMockPlugin("PaperChatPlugin");
        PaperChatTestListener chatListener = new PaperChatTestListener();
        server.server.getPluginManager().registerEvents(chatListener, plugin);

        patchbukkit.events.Event protoChat = patchbukkit.events.Event.newBuilder()
            .setAsyncPlayerChat(
                patchbukkit.events.AsyncPlayerChatEvent.newBuilder()
                    .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()).build())
                    .setMessage("HelloPaperWorld")
                    .build()
            )
            .build();
        byte[] respBytes = org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(
            protoChat.toByteArray(), "PaperChatPlugin"
        );
        assertEquals("HelloPaperWorld", chatListener.receivedMsg.get());
        patchbukkit.events.FireEventResponse resp = patchbukkit.events.FireEventResponse.parseFrom(respBytes);
        assertEquals("ModifiedByPaperChat", resp.getData().getAsyncPlayerChat().getMessage());

        // 8. CraftLivingEntity & extended event round-trip verification
        org.bukkit.entity.Pig pig = world.spawn(new org.bukkit.Location(world, 0, 64, 0), org.bukkit.entity.Pig.class);
        assertNotNull(pig);
        pig.setHealth(7.5);
        assertEquals(7.5, pig.getHealth(), 0.01);
        pig.setPose(org.bukkit.entity.Pose.SITTING, false);
        assertEquals(org.bukkit.entity.Pose.SITTING, pig.getPose());
        pig.remove();

        // Verify TabCompleteEvent & ServerCommandEvent creation + serialization
        patchbukkit.events.Event protoTab = patchbukkit.events.Event.newBuilder()
            .setTabComplete(
                patchbukkit.events.TabCompleteEvent.newBuilder()
                    .setBuffer("/gamemode ")
                    .addCompletions("survival")
                    .addCompletions("creative")
                    .build()
            )
            .build();
        org.bukkit.event.Event tabEvent = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(protoTab);
        assertInstanceOf(org.bukkit.event.server.TabCompleteEvent.class, tabEvent);
        org.bukkit.event.server.TabCompleteEvent tce = (org.bukkit.event.server.TabCompleteEvent) tabEvent;
        assertEquals(List.of("survival", "creative"), tce.getCompletions());
        tce.setCompletions(List.of("spectator"));
        patchbukkit.events.FireEventResponse tabResp = patchbukkit.events.FireEventResponse.parseFrom(
            org.patchbukkit.events.PatchBukkitEventFactory.toFireEventResponse(tce)
        );
        assertEquals(List.of("spectator"), tabResp.getData().getTabComplete().getCompletionsList());

        // 9. Verify comprehensive event instantiation across World, Server, Entity, Vehicle & Hanging events
        org.bukkit.event.Event weatherEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setWeatherChange(patchbukkit.events.WeatherChangeEvent.newBuilder().setToWeatherState(true))
                .build()
        );
        assertInstanceOf(org.bukkit.event.weather.WeatherChangeEvent.class, weatherEv);

        org.bukkit.event.Event pingEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setServerListPing(
                    patchbukkit.events.ServerListPingEvent.newBuilder()
                        .setMotd("Test Ping")
                        .setNumPlayers(5)
                        .setMaxPlayers(20)
                )
                .build()
        );
        assertInstanceOf(org.bukkit.event.server.ServerListPingEvent.class, pingEv);
        assertInstanceOf(com.destroystokyo.paper.event.server.PaperServerListPingEvent.class, pingEv);
        assertDoesNotThrow(() -> {
            for (org.bukkit.entity.Player p : (org.bukkit.event.server.ServerListPingEvent) pingEv) {
                // Must be iterable without throwing UnsupportedOperationException
            }
        });

        org.bukkit.event.Event dmgEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setEntityDamageByEntity(
                    patchbukkit.events.EntityDamageByEntityEvent.newBuilder()
                        .setEntityId(101)
                        .setDamagerId(102)
                        .setDamage(6.0f)
                        .setCause("ENTITY_ATTACK")
                )
                .build()
        );
        assertInstanceOf(org.bukkit.event.entity.EntityDamageByEntityEvent.class, dmgEv);

        org.bukkit.event.Event vehicleCreateEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setVehicleCreate(patchbukkit.events.VehicleCreateEvent.newBuilder().setVehicleId(201))
                .build()
        );
        assertInstanceOf(org.bukkit.event.vehicle.VehicleCreateEvent.class, vehicleCreateEv);

        org.bukkit.event.Event slimeSplitEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setSlimeSplit(patchbukkit.events.SlimeSplitEvent.newBuilder().setEntityId(202).setCount(3))
                .build()
        );
        assertInstanceOf(org.bukkit.event.entity.SlimeSplitEvent.class, slimeSplitEv);

        // 10. Verify Plugin Messaging Channel registration and incoming payload dispatch
        java.util.concurrent.atomic.AtomicReference<byte[]> receivedPayload = new java.util.concurrent.atomic.AtomicReference<>();
        server.server.getMessenger().registerIncomingPluginChannel(
            plugin,
            "patchbukkit:test",
            (ch, p, msg) -> receivedPayload.set(msg)
        );
        org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setPlayerCustomPayload(
                    patchbukkit.events.PlayerCustomPayloadEvent.newBuilder()
                        .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                        .setChannel("patchbukkit:test")
                        .setData(com.google.protobuf.ByteString.copyFromUtf8("hello-channel"))
                )
                .build()
        );
        assertNotNull(receivedPayload.get());
        assertEquals("hello-channel", new String(receivedPayload.get(), java.nio.charset.StandardCharsets.UTF_8));
        assertTrue(player.getListeningPluginChannels().contains("patchbukkit:test"));

        // 11. Verify Custom GUI Inventory open, click (slot/clickType/action/item), and close lifecycle
        org.bukkit.inventory.Inventory customGui = Bukkit.createInventory(
            null,
            27,
            net.kyori.adventure.text.Component.text("Test Menu")
        );
        org.bukkit.inventory.ItemStack guiButton = new org.bukkit.inventory.ItemStack(Material.DIAMOND, 3);
        customGui.setItem(13, guiButton);
        player.openInventory(customGui);
        assertEquals(27, player.getOpenInventory().getTopInventory().getSize());

        org.bukkit.event.Event clickEvRaw = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
            patchbukkit.events.Event.newBuilder()
                .setInventoryClick(
                    patchbukkit.events.InventoryClickEvent.newBuilder()
                        .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                        .setClickType("Right")
                        .setSlot(13)
                        .setRawSlot(13)
                        .setHotbarButton(-1)
                )
                .build()
        );
        assertInstanceOf(org.bukkit.event.inventory.InventoryClickEvent.class, clickEvRaw);
        org.bukkit.event.inventory.InventoryClickEvent clickEv =
            (org.bukkit.event.inventory.InventoryClickEvent) clickEvRaw;
        assertEquals(13, clickEv.getRawSlot());
        assertEquals(13, clickEv.getSlot());
        assertEquals(org.bukkit.event.inventory.ClickType.RIGHT, clickEv.getClick());
        assertEquals(org.bukkit.event.inventory.InventoryAction.PICKUP_HALF, clickEv.getAction());
        assertNotNull(clickEv.getCurrentItem());
        assertEquals(Material.DIAMOND, clickEv.getCurrentItem().getType());
        assertEquals(3, clickEv.getCurrentItem().getAmount());

        // Closing the inventory resets player's open container back to player inventory
        byte[] closeBytes = patchbukkit.events.Event.newBuilder()
            .setInventoryClose(
                patchbukkit.events.InventoryCloseEvent.newBuilder()
                    .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
            )
            .build()
            .toByteArray();
        org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(closeBytes, "");
        assertEquals(
            org.bukkit.event.inventory.InventoryType.CRAFTING,
            player.getOpenInventory().getTopInventory().getType()
        );
    }

    @Test
    void nativePaperPluginDependencyOrderAndStartupPostworldPhasesWork() {
        assertNotNull(Bukkit.getPluginManager().getPlugin("ZzCore"));
        assertNotNull(Bukkit.getPluginManager().getPlugin("MmMiddle"));
        assertNotNull(Bukkit.getPluginManager().getPlugin("AaLeaf"));
        assertTrue(Bukkit.getPluginManager().isPluginEnabled("ZzCore"));
        assertTrue(Bukkit.getPluginManager().isPluginEnabled("MmMiddle"));
        assertTrue(Bukkit.getPluginManager().isPluginEnabled("AaLeaf"));

        int loadZz = PLUGIN_LIFECYCLE_LOG.indexOf("load:ZzCore");
        int loadMm = PLUGIN_LIFECYCLE_LOG.indexOf("load:MmMiddle");
        int loadAa = PLUGIN_LIFECYCLE_LOG.indexOf("load:AaLeaf");
        assertTrue(loadZz >= 0 && loadMm >= 0 && loadAa >= 0, "All 3 plugins must run onLoad: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(loadZz < loadMm, "ZzCore must load before MmMiddle: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(loadMm < loadAa, "MmMiddle must load before AaLeaf: " + PLUGIN_LIFECYCLE_LOG);

        int enableZz = PLUGIN_LIFECYCLE_LOG.indexOf("enable:ZzCore:worlds=0");
        int worldInit = PLUGIN_LIFECYCLE_LOG.indexOf("worldInit:world");
        int worldLoad = PLUGIN_LIFECYCLE_LOG.indexOf("worldLoad:world");
        int enableMm = PLUGIN_LIFECYCLE_LOG.indexOf("enable:MmMiddle:worlds=1");
        int enableAa = PLUGIN_LIFECYCLE_LOG.indexOf("enable:AaLeaf:worlds=1");
        int serverLoad = PLUGIN_LIFECYCLE_LOG.indexOf("serverLoad:STARTUP");

        assertTrue(enableZz >= 0, "STARTUP plugin ZzCore must enable before worlds exist: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(worldInit > enableZz, "WorldInitEvent must fire after STARTUP plugins enable: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(worldLoad > worldInit, "WorldLoadEvent must fire after WorldInitEvent: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(enableMm > worldLoad, "POSTWORLD plugin MmMiddle must enable after worlds load: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(enableAa > enableMm, "POSTWORLD plugin AaLeaf must enable after MmMiddle: " + PLUGIN_LIFECYCLE_LOG);
        assertTrue(serverLoad > enableAa, "ServerLoadEvent(STARTUP) must fire after POSTWORLD plugins enable: " + PLUGIN_LIFECYCLE_LOG);
    }

    @Test
    void bridgePatcherComposesMultiBridgeTargetsWithoutClobbering() {
        List<String> craftServerSources = BridgePatcher.getAppliedSources(CraftServer.class);
        assertTrue(craftServerSources.contains("ServerBridge"), "CraftServer must have ServerBridge: " + craftServerSources);
        assertTrue(craftServerSources.contains("CommandBridge"), "CraftServer must have CommandBridge: " + craftServerSources);

        List<String> humanSources = BridgePatcher.getAppliedSources(org.bukkit.craftbukkit.entity.CraftHumanEntity.class);
        assertTrue(humanSources.contains("PlayerBridge"), "CraftHumanEntity must have PlayerBridge: " + humanSources);
        assertTrue(humanSources.contains("InventoryBridge"), "CraftHumanEntity must have InventoryBridge: " + humanSources);

        List<String> livingSources = BridgePatcher.getAppliedSources(org.bukkit.craftbukkit.entity.CraftLivingEntity.class);
        assertEquals(List.of("EntityBridge"), livingSources, "CraftLivingEntity must be owned by EntityBridge");

        List<String> emptyChunkSources = BridgePatcher.getAppliedSources(net.minecraft.world.level.chunk.EmptyLevelChunk.class);
        assertEquals(List.of("WorldBridge"), emptyChunkSources, "EmptyLevelChunk must be patched cleanly by WorldBridge");
    }

    @Test
    void virtualPlayersAreVisibleInWorldGetPlayersAndBundlePacketsUnpack() {
        java.util.UUID uuid = java.util.UUID.randomUUID();
        net.minecraft.server.level.ServerPlayer sp =
            VirtualChannelManager.getInstance().getOrCreateServerPlayer(uuid, "WorldPlayer", 4242);
        assertNotNull(sp);

        org.bukkit.World overworld = Bukkit.getWorld("world");
        assertNotNull(overworld);
        assertTrue(
            overworld.getPlayers().stream().anyMatch(p -> p.getUniqueId().equals(uuid)),
            "world.getPlayers() must include virtual player"
        );

        // Verify ClientboundBundlePacket unpacks cleanly in bundle_packer without throwing
        org.patchbukkit.network.PatchBukkitVirtualChannel channel =
            (org.patchbukkit.network.PatchBukkitVirtualChannel) sp.connection.connection.channel;
        assertNotNull(channel);
        channel.setSuppressOutboundBridge(true);
        java.util.List<net.minecraft.network.protocol.Packet<? super net.minecraft.network.protocol.game.ClientGamePacketListener>> sub =
            java.util.List.of(
                new ClientboundSystemChatPacket(net.minecraft.network.chat.Component.literal("one"), false),
                new ClientboundSystemChatPacket(net.minecraft.network.chat.Component.literal("two"), false)
            );
        net.minecraft.network.protocol.game.ClientboundBundlePacket bundle =
            new net.minecraft.network.protocol.game.ClientboundBundlePacket(sub);
        assertDoesNotThrow(() -> {
            channel.writeOutbound(bundle);
            channel.flushOutbound();
        });

        VirtualChannelManager.getInstance().removePlayer(uuid);
        assertFalse(
            overworld.getPlayers().stream().anyMatch(p -> p.getUniqueId().equals(uuid)),
            "world.getPlayers() must no longer include removed player"
        );
    }

    @Test
    void eventFactoryHandlesAirClicksDoubleSlashesNullMessagesPermissionsAndDamageCauses() throws Exception {
        java.util.UUID uuid = java.util.UUID.randomUUID();
        net.minecraft.server.level.ServerPlayer sp =
            VirtualChannelManager.getInstance().getOrCreateServerPlayer(uuid, "EventTester", 7777);
        assertNotNull(sp);
        org.bukkit.entity.Player player = sp.getBukkitEntity();
        org.bukkit.plugin.Plugin plugin = Bukkit.getPluginManager().getPlugin("ZzCore");
        assertNotNull(plugin);

        try {
            // 1. Air click PlayerInteractEvent must NOT be auto-cancelled
            byte[] airClickRespBytes = org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(
                patchbukkit.events.Event.newBuilder()
                    .setPlayerInteract(
                        patchbukkit.events.PlayerInteractEvent.newBuilder()
                            .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                            .setAction("RIGHT_CLICK_AIR")
                    )
                    .build()
                    .toByteArray(),
                ""
            );
            patchbukkit.events.FireEventResponse airClickResp = patchbukkit.events.FireEventResponse.parseFrom(airClickRespBytes);
            assertFalse(airClickResp.getCancelled(), "RIGHT_CLICK_AIR must not be auto-cancelled when no listener denies item use");

            // 2. PlayerCommandSendEvent must preserve double-slash commands like //wand
            org.bukkit.event.Event wandEv = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
                patchbukkit.events.Event.newBuilder()
                    .setPlayerCommandSend(
                        patchbukkit.events.PlayerCommandSendEvent.newBuilder()
                            .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                            .setCommand("/wand")
                    )
                    .build()
            );
            assertInstanceOf(org.bukkit.event.player.PlayerCommandPreprocessEvent.class, wandEv);
            assertEquals("//wand", ((org.bukkit.event.player.PlayerCommandPreprocessEvent) wandEv).getMessage());

            // 3. PlayerDeathEvent preserves keepInventory=true and null deathMessage sets clearDeathMessage
            org.bukkit.event.Event deathEvRaw = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
                patchbukkit.events.Event.newBuilder()
                    .setPlayerDeath(
                        patchbukkit.events.PlayerDeathEvent.newBuilder()
                            .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                            .setKeepInventory(true)
                            .setDroppedExp(12)
                            .setDeathMessage("EventTester fell")
                    )
                    .build()
            );
            assertInstanceOf(org.bukkit.event.entity.PlayerDeathEvent.class, deathEvRaw);
            org.bukkit.event.entity.PlayerDeathEvent deathEv = (org.bukkit.event.entity.PlayerDeathEvent) deathEvRaw;
            assertTrue(deathEv.getKeepInventory(), "keepInventory from Pumpkin must be preserved on PlayerDeathEvent");
            deathEv.deathMessage(null);
            patchbukkit.events.FireEventResponse deathResp =
                patchbukkit.events.FireEventResponse.parseFrom(org.patchbukkit.events.PatchBukkitEventFactory.toFireEventResponse(deathEv));
            assertTrue(deathResp.getData().getPlayerDeath().getClearDeathMessage(), "Setting deathMessage(null) must set clearDeathMessage");

            // 4. PlayerJoinEvent(null) & PlayerQuitEvent(null) set clear_*_message
            org.bukkit.event.player.PlayerJoinEvent joinEv = new org.bukkit.event.player.PlayerJoinEvent(player, (Component) null);
            patchbukkit.events.FireEventResponse joinResp =
                patchbukkit.events.FireEventResponse.parseFrom(org.patchbukkit.events.PatchBukkitEventFactory.toFireEventResponse(joinEv));
            assertTrue(joinResp.getData().getPlayerJoin().getClearJoinMessage());

            org.bukkit.event.player.PlayerQuitEvent quitEv = new org.bukkit.event.player.PlayerQuitEvent(player, (Component) null);
            patchbukkit.events.FireEventResponse quitResp =
                patchbukkit.events.FireEventResponse.parseFrom(org.patchbukkit.events.PatchBukkitEventFactory.toFireEventResponse(quitEv));
            assertTrue(quitResp.getData().getPlayerLeave().getClearLeaveMessage());

            // 5. PlayerPermissionCheckEvent evaluates Bukkit PermissionAttachment
            org.bukkit.permissions.PermissionAttachment att = player.addAttachment(plugin);
            att.setPermission("patchbukkit.custom.perm", true);
            byte[] permRespBytes = org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(
                patchbukkit.events.Event.newBuilder()
                    .setPlayerPermissionCheck(
                        patchbukkit.events.PlayerPermissionCheckEvent.newBuilder()
                            .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                            .setPermission("patchbukkit.custom.perm")
                            .setResult(false)
                    )
                    .build()
                    .toByteArray(),
                ""
            );
            patchbukkit.events.FireEventResponse permResp = patchbukkit.events.FireEventResponse.parseFrom(permRespBytes);
            assertTrue(permResp.getData().getPlayerPermissionCheck().getResult(), "PermissionAttachment must grant permission in PlayerPermissionCheckEvent");
            att.remove();

            // 6. EntityDamageByEntityEvent maps authentic DamageCause and serializes mutated damage
            org.bukkit.event.Event dmgEvRaw = org.patchbukkit.events.PatchBukkitEventFactory.createEvent(
                patchbukkit.events.Event.newBuilder()
                    .setEntityDamageByEntity(
                        patchbukkit.events.EntityDamageByEntityEvent.newBuilder()
                            .setEntityId(sp.getId())
                            .setDamagerId(sp.getId())
                            .setDamage(6.0f)
                            .setCause("arrow")
                    )
                    .build()
            );
            assertInstanceOf(org.bukkit.event.entity.EntityDamageByEntityEvent.class, dmgEvRaw);
            org.bukkit.event.entity.EntityDamageByEntityEvent dmgEv =
                (org.bukkit.event.entity.EntityDamageByEntityEvent) dmgEvRaw;
            assertEquals(org.bukkit.event.entity.EntityDamageEvent.DamageCause.PROJECTILE, dmgEv.getCause());
            dmgEv.setDamage(9.5);
            patchbukkit.events.FireEventResponse dmgResp =
                patchbukkit.events.FireEventResponse.parseFrom(org.patchbukkit.events.PatchBukkitEventFactory.toFireEventResponse(dmgEv));
            assertEquals(patchbukkit.events.Event.DataCase.ENTITY_DAMAGE_BY_ENTITY, dmgResp.getData().getDataCase());
            assertEquals(9.5f, dmgResp.getData().getEntityDamageByEntity().getDamage(), 0.01f);

            // 7. PlayerAnimationEvent fires ONCE (not twice via PlayerArmSwingEvent + PlayerAnimationEvent)
            java.util.concurrent.atomic.AtomicInteger animCount = new java.util.concurrent.atomic.AtomicInteger(0);
            org.bukkit.event.Listener animListener = new org.bukkit.event.Listener() {
                @org.bukkit.event.EventHandler
                public void onAnim(org.bukkit.event.player.PlayerAnimationEvent e) {
                    animCount.incrementAndGet();
                }
            };
            Bukkit.getPluginManager().registerEvents(animListener, plugin);
            try {
                org.patchbukkit.events.PatchBukkitEventFactory.fireEventFromBytes(
                    patchbukkit.events.Event.newBuilder()
                        .setPlayerAnimation(
                            patchbukkit.events.PlayerAnimationEvent.newBuilder()
                                .setPlayerUuid(patchbukkit.common.UUID.newBuilder().setValue(uuid.toString()))
                                .setAnimationType("ARM_SWING")
                        )
                        .build()
                        .toByteArray(),
                    ""
                );
                assertEquals(1, animCount.get(), "PlayerAnimationEvent must fire exactly once per swing");
            } finally {
                org.bukkit.event.HandlerList.unregisterAll(animListener);
            }
        } finally {
            VirtualChannelManager.getInstance().removePlayer(uuid);
        }
    }

    @Test
    void schedulerHeartbeatAdvancesServerTickCountAndDrainsProcessQueue() {
        int tickBefore = server.getTickCount();
        java.util.concurrent.atomic.AtomicBoolean queueRan = new java.util.concurrent.atomic.AtomicBoolean(false);
        server.processQueue.add(() -> queueRan.set(true));

        SchedulerBridge.heartbeat();

        assertTrue(server.getTickCount() > tickBefore, "MinecraftServer.tickCount must advance on heartbeat");
        assertTrue(queueRan.get(), "MinecraftServer.processQueue must drain on heartbeat");
    }
}

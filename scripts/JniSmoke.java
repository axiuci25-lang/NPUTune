import com.nputune.bridge.NativeBridge;

import java.nio.file.Files;
import java.nio.file.Path;

/**
 * JNI 冒烟测试：直接通过 NativeBridge 初始化 Rust 核心、查询快照、下发命令并退出。
 * 用法：java -cp nputune-app.jar;build/jnitest JniSmoke <临时数据目录>
 * 运行前把 nputune_core.dll 与 onnxruntime.dll 放到 jar 同目录，或设置 NPUTUNE_CORE_DLL / NPUTUNE_ORT_DLL。
 */
public class JniSmoke {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args.length > 0 ? args[0] : "jni_smoke_data");
        Files.createDirectories(dir);
        NativeBridge.INSTANCE.ensureLoaded();

        String init = NativeBridge.INSTANCE.nativeInit(dir.toAbsolutePath().toString(), System.getProperty("java.home") + "\\bin\\java.exe");
        System.out.println("version=" + NativeBridge.INSTANCE.nativeVersion());
        System.out.println("init_ok=" + init.contains("\"ok\":true") + " len=" + init.length());

        String snapshot = NativeBridge.INSTANCE.nativeSnapshot();
        System.out.println("snapshot_backend_real=" + snapshot.contains("\"backend\":\"real\""));
        System.out.println("snapshot_has_model=" + snapshot.contains("\"model\":{"));

        // 手动 5 档：应切到手动模式并立刻套用性能叠加层
        String cmd = NativeBridge.INSTANCE.nativeCommand("{\"cmd\":\"set_manual_level\",\"level\":5}");
        System.out.println("cmd_ok=" + cmd.contains("\"ok\":true")
                + " mode_manual=" + cmd.contains("\"mode\":\"manual\"")
                + " perf_overlay=" + cmd.contains("\"overlay\":\"best-performance\"")
                + " level5=" + cmd.contains("\"current\":5"));

        // 非法参数必须被拒绝
        String bad = NativeBridge.INSTANCE.nativeCommand("{\"cmd\":\"set_manual_level\",\"level\":42}");
        System.out.println("bad_rejected=" + bad.contains("\"ok\":false"));

        // 切回智能模式
        String smart = NativeBridge.INSTANCE.nativeCommand("{\"cmd\":\"set_mode\",\"mode\":\"smart\"}");
        System.out.println("smart_ok=" + smart.contains("\"ok\":true") + " mode_smart=" + smart.contains("\"mode\":\"smart\""));

        String stop = NativeBridge.INSTANCE.nativeShutdown();
        System.out.println("shutdown=" + stop);
    }
}

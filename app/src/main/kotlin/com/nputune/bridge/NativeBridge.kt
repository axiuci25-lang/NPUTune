package com.nputune.bridge

import java.io.File

/**
 * Rust 核心（nputune_core.dll）的 JNI 桥。
 * 所有数据以 JSON 字符串跨越 JNI 边界。
 */
object NativeBridge {
    @Volatile
    private var loaded = false

    fun ensureLoaded() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            val candidates = buildList {
                System.getProperty("nputune.lib")?.let { add(File(it)) }
                System.getenv("NPUTUNE_CORE_DLL")?.let { add(File(it)) }
                val codeDir = runCatching {
                    File(NativeBridge::class.java.protectionDomain.codeSource.location.toURI()).parentFile
                }.getOrNull()
                codeDir?.let { dir ->
                    add(File(dir, "nputune_core.dll"))
                    add(File(dir, "runtime/nputune_core.dll"))
                }
                val exeDir = runCatching {
                    File(ProcessHandle.current().info().command().orElse("")).parentFile
                }.getOrNull()
                exeDir?.let { dir ->
                    add(File(dir, "nputune_core.dll"))
                    add(File(dir, "runtime/nputune_core.dll"))
                }
            }
            val dll = candidates.firstOrNull { it.isFile }
                ?: error("未找到 nputune_core.dll，已查找：${candidates.joinToString()}")
            System.load(dll.absolutePath)
            loaded = true
        }
    }

    external fun nativeInit(dataDir: String, exePath: String): String
    external fun nativeSnapshot(): String
    external fun nativeCommand(cmdJson: String): String
    external fun nativeShutdown(): String
    external fun nativeVersion(): String
}

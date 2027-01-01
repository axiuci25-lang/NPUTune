package com.nputune

import com.nputune.bridge.NativeBridge
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

val CoreJson = Json { ignoreUnknownKeys = true; isLenient = true }

// ---------- JsonObject 读取辅助 ----------
fun JsonObject.objOrNull(key: String): JsonObject? = this[key]?.let { if (it is JsonObject) it else null }
fun JsonObject.str(key: String): String? = this[key]?.jsonPrimitive?.contentOrNull
fun JsonObject.intOrNull(key: String): Int? = this[key]?.jsonPrimitive?.intOrNull
fun JsonObject.dblOrNull(key: String): Double? = this[key]?.jsonPrimitive?.doubleOrNull
fun JsonObject.boolOrNull(key: String): Boolean? = this[key]?.jsonPrimitive?.booleanOrNull
fun JsonObject.dbl(key: String, def: Double = 0.0): Double = dblOrNull(key) ?: def
fun JsonObject.int(key: String, def: Int = 0): Int = intOrNull(key) ?: def
fun JsonObject.bool(key: String, def: Boolean = false): Boolean = boolOrNull(key) ?: def
fun JsonObject.str(key: String, def: String = ""): String = str(key) ?: def
fun JsonObject.arr(key: String): List<JsonElement> = this[key]?.jsonArray?.toList() ?: emptyList()

object CoreClient {
    fun init(dataDir: String, exePath: String): JsonObject {
        NativeBridge.ensureLoaded()
        val raw = NativeBridge.nativeInit(dataDir, exePath)
        return runCatching { CoreJson.parseToJsonElement(raw).jsonObject }.getOrElse {
            buildJsonObject { put("error", "核心返回无法解析: ${raw.take(200)}") }
        }
    }

    fun snapshot(): JsonObject {
        return runCatching { CoreJson.parseToJsonElement(NativeBridge.nativeSnapshot()).jsonObject }
            .getOrElse { buildJsonObject { put("error", "快照解析失败: ${it.message}") } }
    }

    /** 发送命令；返回 (是否成功, 错误信息, 数据) */
    fun command(cmd: JsonObject): Triple<Boolean, String?, JsonObject?> {
        val raw = NativeBridge.nativeCommand(cmd.toString())
        return runCatching {
            val obj = CoreJson.parseToJsonElement(raw).jsonObject
            val ok = obj.bool("ok")
            val data = obj.objOrNull("data")
            Triple(ok, obj.str("error"), data)
        }.getOrElse { Triple(false, "命令返回无法解析: ${raw.take(200)}", null) }
    }

    fun shutdown() {
        runCatching { NativeBridge.nativeShutdown() }
    }
}

data class HistoryPoint(
    val seq: Int,
    val ts: Long,
    val npuUtil: Double,
    val packageW: Double,
    val tempC: Double,
    val cpuPct: Double,
    val level: Int,
)

package com.nputune.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nputune.CoreClient
import com.nputune.CoreJson
import com.nputune.HistoryPoint
import com.nputune.arr
import com.nputune.bool
import com.nputune.dbl
import com.nputune.dblOrNull
import com.nputune.int
import com.nputune.intOrNull
import com.nputune.objOrNull
import com.nputune.str
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import top.yukonga.miuix.kmp.basic.Button
import top.yukonga.miuix.kmp.basic.ButtonDefaults
import top.yukonga.miuix.kmp.basic.Card
import top.yukonga.miuix.kmp.basic.HorizontalDivider
import top.yukonga.miuix.kmp.basic.LinearProgressIndicator
import top.yukonga.miuix.kmp.basic.RangeSlider
import top.yukonga.miuix.kmp.basic.Scaffold
import top.yukonga.miuix.kmp.basic.Slider
import top.yukonga.miuix.kmp.basic.SmallTitle
import top.yukonga.miuix.kmp.basic.Switch
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.basic.TextButton
import top.yukonga.miuix.kmp.basic.TopAppBar
import top.yukonga.miuix.kmp.theme.ColorSchemeMode
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.ThemeController
import java.util.Locale

private val LEVEL_NAMES = mapOf(1 to "1 极省电", 2 to "2 省电", 3 to "3 均衡", 4 to "4 性能", 5 to "5 满血")
private val OVERLAY_NAMES = mapOf(
    "best-power-efficiency" to "节能（Windows 电源模式）",
    "balanced" to "平衡（Windows 电源模式）",
    "best-performance" to "性能（Windows 电源模式）",
)
private val SOURCE_NAMES = mapOf(
    "manual" to "手动",
    "model" to "小模型决策",
    "heuristic-warmup" to "规则预热（模型学习中）",
    "heuristic" to "规则引擎",
    "heuristic-no-model" to "规则引擎（无模型）",
    "fallback" to "异常回退",
    "thermal-guard" to "温度保护强制降档",
    "init" to "初始化",
)
private val WARN_COLOR = Color(0xFFE5484D)
private val OK_COLOR = Color(0xFF30A46C)
private val SOC_COLOR = Color(0xFFFF9F0A)
private val LEVEL_COLOR = Color(0xFF8E8E93)

private fun fmt(v: Double?, digits: Int = 1): String =
    if (v == null) "N/A" else String.format(Locale.US, "%.${digits}f", v)

@Composable
fun NpuTuneApp(exePath: String, dataDir: String) {
    var snap by remember { mutableStateOf<JsonObject?>(null) }
    var history by remember { mutableStateOf<List<HistoryPoint>>(emptyList()) }
    var errorText by remember { mutableStateOf<String?>(null) }

    fun accept(s: JsonObject) {
        snap = s
        val ts = s.dbl("ts", 0.0).toLong()
        val last = history.lastOrNull()
        if (s["error"] == null && ts != last?.ts) {
            val npu = s.objOrNull("npu")
            val power = s.objOrNull("power")
            val thermal = s.objOrNull("thermal")
            val sys = s.objOrNull("system")
            val lvl = s.objOrNull("level")?.int("current", 3) ?: 3
            val p = HistoryPoint(
                ts = ts,
                npuUtil = npu?.dbl("util_pct") ?: 0.0,
                socW = power?.dblOrNull("soc_w") ?: 0.0,
                tempC = thermal?.dblOrNull("temp_c") ?: 0.0,
                cpuPct = sys?.dbl("cpu_pct") ?: 0.0,
                level = lvl,
            )
            history = (history + p).takeLast(120)
        }
    }

    fun send(cmd: JsonObject) {
        val (ok, err, data) = CoreClient.command(cmd)
        if (ok && data != null) {
            accept(data)
            errorText = null
        } else {
            errorText = err ?: "命令失败"
        }
    }

    LaunchedEffect(Unit) {
        // 首次同步（NativeBridge 已在 main 中加载并 init，这里再取一次保证有数据）
        val first = withContext(Dispatchers.IO) { CoreClient.snapshot() }
        accept(first)
        while (isActive) {
            delay(500)
            val s = withContext(Dispatchers.IO) { CoreClient.snapshot() }
            accept(s)
        }
    }

    LaunchedEffect(errorText) {
        if (errorText != null) {
            delay(5000)
            errorText = null
        }
    }

    val theme = snap?.objOrNull("settings")?.str("theme", "system") ?: "system"
    val mode = when (theme) {
        "light" -> ColorSchemeMode.Light
        "dark" -> ColorSchemeMode.Dark
        else -> ColorSchemeMode.System
    }
    val controller = remember(theme) { ThemeController(colorSchemeMode = mode) }

    MiuixTheme(controller = controller) {
        val colors = MiuixTheme.colorScheme
        Scaffold(
            containerColor = colors.background,
            topBar = {
                TopAppBar(
                    title = "NPUTune",
                    subtitle = "NPU 功耗面板 · Rust 核心 + Miuix 界面",
                    expandable = false,
                )
            },
        ) { padding ->
            val s = snap
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 18.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                if (s == null) {
                    Card(modifier = Modifier.fillMaxWidth(), insideMargin = PaddingValues(18.dp)) {
                        Text("正在连接 Rust 核心…", fontSize = 15.sp)
                    }
                    return@Scaffold
                }
                if (s["error"] != null) {
                    Card(modifier = Modifier.fillMaxWidth(), insideMargin = PaddingValues(18.dp)) {
                        Text("核心错误：${s["error"].toString()}", color = WARN_COLOR, fontSize = 15.sp)
                    }
                    return@Scaffold
                }
                if (errorText != null) {
                    Card(modifier = Modifier.fillMaxWidth(), insideMargin = PaddingValues(14.dp)) {
                        Text("操作失败：$errorText", color = WARN_COLOR, fontSize = 14.sp)
                    }
                }
                OverviewSection(s, exePath, dataDir)
                ControlSection(s, onSend = ::send)
                HistorySection(s, history)
                MetricDetailsSection(s)
                ModelSection(s, onSend = ::send)
                KnobsSection(s)
                AlertsSection(s, onSend = ::send)
                SettingsSection(s, onSend = ::send)
                PluginSection(s)
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

// ===================== 各分区 =====================

@Composable
private fun SectionCard(title: String, trailing: @Composable RowScope.() -> Unit = {}, content: @Composable ColumnScope.() -> Unit) {
    val colors = MiuixTheme.colorScheme
    Card(modifier = Modifier.fillMaxWidth(), insideMargin = PaddingValues(16.dp)) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                Text(title, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = colors.onSurface, modifier = Modifier.weight(1f))
                trailing()
            }
            HorizontalDivider(color = colors.dividerLine)
            content()
        }
    }
}

@Composable
private fun Tag(text: String, color: Color = MiuixTheme.colorScheme.primary, contentColor: Color = MiuixTheme.colorScheme.onPrimary) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(50))
            .background(color)
            .padding(horizontal = 10.dp, vertical = 3.dp),
    ) {
        Text(text, color = contentColor, fontSize = 12.sp, fontWeight = FontWeight.Medium)
    }
}

@Composable
private fun OverviewSection(s: JsonObject, exePath: String, dataDir: String) {
    val colors = MiuixTheme.colorScheme
    val npu = s.objOrNull("npu")
    val power = s.objOrNull("power")
    val thermal = s.objOrNull("thermal")
    val sys = s.objOrNull("system")
    val level = s.objOrNull("level")
    val backend = s.str("backend", "-")
    val npuPresent = npu?.bool("present") ?: false
    val util = npu?.dbl("util_pct") ?: 0.0
    val socW = power?.dblOrNull("soc_w")
    val temp = thermal?.dblOrNull("temp_c")
    val wall = thermal?.dbl("temp_wall_c", 80.0) ?: 80.0
    val mode = s.str("mode", "smart")
    val curLevel = level?.int("current", 3) ?: 3
    val source = level?.str("source", "") ?: ""

    SectionCard(title = "实时总览") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Tag(if (mode == "smart") "智能模式" else "手动模式", color = if (mode == "smart") colors.primary else colors.secondaryVariant, contentColor = if (mode == "smart") colors.onPrimary else colors.onSecondaryVariant)
            Tag("当前档位 ${LEVEL_NAMES[curLevel]}", color = colors.surfaceContainerHigh, contentColor = colors.onSurfaceContainerHigh)
            Tag("决策来源：${SOURCE_NAMES[source] ?: source}", color = colors.surfaceContainerHigh, contentColor = colors.onSurfaceContainerHigh)
            if (!npuPresent) Tag("未检测到 NPU", color = WARN_COLOR, contentColor = Color.White)
        }
        BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
            if (maxWidth < 860.dp) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        NpuTile(util, Modifier.weight(1f))
                        SocTile(socW, power, Modifier.weight(1f))
                    }
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        TempTile(temp, wall, Modifier.weight(1f))
                        CpuTile(sys, Modifier.weight(1f))
                    }
                }
            } else {
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    NpuTile(util, Modifier.weight(1f))
                    SocTile(socW, power, Modifier.weight(1f))
                    TempTile(temp, wall, Modifier.weight(1f))
                    CpuTile(sys, Modifier.weight(1f))
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("后端：$backend", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
            Text("·", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
            Text("NPU 专属功耗/频率：N/A（Windows 无公开读取接口）", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
        }
        val notes = s.arr("notes")
        if (notes.isNotEmpty()) {
            Text(notes.joinToString("；") { it.toString().trim('"') }, fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
        }
    }
}

@Composable
private fun NpuTile(util: Double, modifier: Modifier = Modifier) {
    MetricTile("NPU 利用率", fmt(util, 1), "%", modifier) {
        LinearProgressIndicator(progress = { (util / 100.0).toFloat().coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth().height(6.dp))
    }
}

@Composable
private fun SocTile(socW: Double?, power: JsonObject?, modifier: Modifier = Modifier) {
    val colors = MiuixTheme.colorScheme
    MetricTile("SoC 封装功耗", fmt(socW, 1), "W", modifier) {
        Text(
            "RAPL Package（CPU 域 ${fmt(power?.dblOrNull("cpu_w"), 1)} W · DRAM ${fmt(power?.dblOrNull("dram_w"), 2)} W）",
            fontSize = 11.sp,
            color = colors.onSurfaceVariantSummary,
        )
    }
}

@Composable
private fun TempTile(temp: Double?, wall: Double, modifier: Modifier = Modifier) {
    val colors = MiuixTheme.colorScheme
    MetricTile("温度（系统热区）", fmt(temp, 1), "°C", modifier) {
        val frac = if (temp != null) ((temp / wall).toFloat()).coerceIn(0f, 1f) else 0f
        LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(6.dp))
        Text("温度墙 ${fmt(wall, 0)} °C", fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
    }
}

@Composable
private fun CpuTile(sys: JsonObject?, modifier: Modifier = Modifier) {
    val colors = MiuixTheme.colorScheme
    MetricTile("CPU 利用率", fmt(sys?.dblOrNull("cpu_pct"), 1), "%", modifier) {
        val ac = sys?.bool("on_ac") ?: true
        val bat = sys?.dblOrNull("battery_pct")
        Text(
            if (ac) "插电中 · 电池 ${fmt(bat, 0)}%" else "电池供电 · ${fmt(bat, 0)}%",
            fontSize = 11.sp,
            color = colors.onSurfaceVariantSummary,
        )
    }
}

@Composable
private fun MetricTile(label: String, value: String, unit: String, modifier: Modifier = Modifier, footer: @Composable () -> Unit = {}) {
    val colors = MiuixTheme.colorScheme
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(16.dp))
            .background(colors.surfaceContainer)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(label, fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
        Row(verticalAlignment = Alignment.Bottom) {
            Text(value, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = colors.onSurface)
            Spacer(Modifier.width(4.dp))
            Text(unit, fontSize = 13.sp, color = colors.onSurfaceVariantSummary, modifier = Modifier.padding(bottom = 4.dp))
        }
        footer()
    }
}

@Composable
private fun ControlSection(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val colors = MiuixTheme.colorScheme
    val mode = s.str("mode", "smart")
    val level = s.objOrNull("level") ?: return
    val manual = level.int("manual", 3)
    val minB = level.int("min", 1)
    val maxB = level.int("max", 5)
    val perfFloor = level.int("perf_floor", 3)
    val wall = s.objOrNull("thermal")?.dbl("temp_wall_c", 80.0) ?: 80.0
    val heuristic = level.int("heuristic", 3)
    val suggested = level.intOrNull("model_suggested")

    var dragBounds by remember { mutableStateOf<ClosedFloatingPointRange<Float>?>(null) }
    var dragWall by remember { mutableStateOf<Float?>(null) }
    var dragFloor by remember { mutableStateOf<Float?>(null) }

    SectionCard(title = "功耗档位控制") {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                Text("智能调整", fontSize = 14.sp, color = colors.onSurface)
                Text("用小模型（ONNX LSTM + 在线微调）按负载/温度/供电自动选档", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
            }
            Switch(checked = mode == "smart", onCheckedChange = { checked ->
                onSend(buildJsonObject { put("cmd", "set_mode"); put("mode", if (checked) "smart" else "manual") })
            })
        }
        HorizontalDivider(color = colors.dividerLine)
        Text("手动档位（点击即切到手动模式并立即生效，同时作为个性化反馈样本）", fontSize = 13.sp, color = colors.onSurface)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
            for (lv in 1..5) {
                val selected = mode == "manual" && manual == lv
                TextButton(
                    text = LEVEL_NAMES[lv] ?: "$lv",
                    onClick = { onSend(buildJsonObject { put("cmd", "set_manual_level"); put("level", lv) }) },
                    colors = ButtonDefaults.textButtonColors(
                        color = if (selected) colors.primary else colors.surfaceContainerHigh,
                        textColor = if (selected) colors.onPrimary else colors.onSurface,
                    ),
                )
            }
        }
        HorizontalDivider(color = colors.dividerLine)
        Text("智能模式可调区间：${(dragBounds?.start ?: minB.toFloat()).toInt()} ～ ${(dragBounds?.endInclusive ?: maxB.toFloat()).toInt()} 档（模型输出绝不会越界）", fontSize = 13.sp, color = colors.onSurface)
        RangeSlider(
            value = dragBounds ?: (minB.toFloat()..maxB.toFloat()),
            onValueChange = { dragBounds = it },
            valueRange = 1f..5f,
            onValueChangeFinished = {
                dragBounds?.let { r ->
                    val lo = r.start.toInt().coerceIn(1, 5)
                    val hi = r.endInclusive.toInt().coerceIn(1, 5)
                    if (lo <= hi) onSend(buildJsonObject { put("cmd", "set_bounds"); put("min", lo); put("max", hi) })
                }
                dragBounds = null
            },
        )
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                Text("温度墙：${fmt((dragWall ?: wall.toFloat()).toDouble(), 0)} °C", fontSize = 13.sp, color = colors.onSurface)
                Slider(
                    value = dragWall ?: wall.toFloat(),
                    onValueChange = { dragWall = it },
                    valueRange = 55f..100f,
                    onValueChangeFinished = {
                        dragWall?.let { w -> onSend(buildJsonObject { put("cmd", "set_temp_wall"); put("temp_wall_c", w.toDouble()) }) }
                        dragWall = null
                    },
                )
            }
            Column(Modifier.weight(1f)) {
                Text("性能下限：${(dragFloor ?: perfFloor.toFloat()).toInt()} 档（有负载时至少保持）", fontSize = 13.sp, color = colors.onSurface)
                Slider(
                    value = dragFloor ?: perfFloor.toFloat(),
                    onValueChange = { dragFloor = it },
                    valueRange = 1f..5f,
                    onValueChangeFinished = {
                        val f = (dragFloor ?: perfFloor.toFloat()).toInt().coerceIn(1, 5)
                        onSend(buildJsonObject { put("cmd", "set_perf_floor"); put("perf_floor", f) })
                        dragFloor = null
                    },
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Tag("规则目标 ${LEVEL_NAMES[heuristic] ?: heuristic}", color = colors.surfaceContainerHigh, contentColor = colors.onSurfaceContainerHigh)
            Tag(
                if (suggested != null) "模型建议 ${LEVEL_NAMES[suggested] ?: suggested}" else "模型建议 N/A",
                color = colors.surfaceContainerHigh,
                contentColor = colors.onSurfaceContainerHigh,
            )
        }
    }
}

@Composable
private fun HistorySection(s: JsonObject, history: List<HistoryPoint>) {
    val colors = MiuixTheme.colorScheme
    SectionCard(title = "历史曲线（最近 ${history.size} 个采样点）") {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            LegendDot(colors.primary, "NPU 利用率 0–100%")
            LegendDot(SOC_COLOR, "SoC 功耗 0–40W")
            LegendDot(WARN_COLOR, "温度 30–90°C")
            LegendDot(LEVEL_COLOR, "档位 1–5（虚线）")
        }
        Canvas(modifier = Modifier.fillMaxWidth().height(170.dp)) {
            val w = size.width
            val h = size.height
            for (i in 0..4) {
                val y = h * i / 4f
                drawLine(colors.dividerLine, Offset(0f, y), Offset(w, y), strokeWidth = 1f)
            }
            if (history.size < 2) return@Canvas
            fun build(sel: (HistoryPoint) -> Float): Path {
                val p = Path()
                history.forEachIndexed { idx, pt ->
                    val x = w * idx / (history.size - 1).toFloat()
                    val y = h * (1f - sel(pt).coerceIn(0f, 1f))
                    if (idx == 0) p.moveTo(x, y) else p.lineTo(x, y)
                }
                return p
            }
            drawPath(build { (it.npuUtil / 100.0).toFloat() }, colors.primary, style = Stroke(width = 2.4f))
            drawPath(build { (it.socW / 40.0).toFloat() }, SOC_COLOR, style = Stroke(width = 2.4f))
            drawPath(build { ((it.tempC - 30.0) / 60.0).toFloat() }, WARN_COLOR, style = Stroke(width = 2.4f))
            drawPath(
                build { (((it.level - 1) / 4.0) * 0.92 + 0.04).toFloat() },
                LEVEL_COLOR,
                style = Stroke(width = 1.6f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(7f, 6f))),
            )
        }
        Text("采样周期 ${s.objOrNull("settings")?.int("sample_interval_ms", 1000)} ms · 累计周期 ${s.int("tick", 0)}", fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
    }
}

@Composable
private fun LegendDot(color: Color, label: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(9.dp).clip(CircleShape).background(color))
        Spacer(Modifier.width(5.dp))
        Text(label, fontSize = 11.sp, color = MiuixTheme.colorScheme.onSurfaceVariantSummary)
    }
}

@Composable
private fun MetricDetailsSection(s: JsonObject) {
    val colors = MiuixTheme.colorScheme
    val npu = s.objOrNull("npu")
    val procs = npu?.arr("processes") ?: emptyList()
    SectionCard(title = "NPU 活跃进程") {
        if (procs.isEmpty()) {
            Text("当前没有 engtype_neural 活动实例（NPU 空闲或当前没有进程使用 NPU）", fontSize = 13.sp, color = colors.onSurfaceVariantSummary)
        } else {
            for (p in procs) {
                val o = p as? JsonObject ?: continue
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                    Text(o.str("name", "?"), fontSize = 13.sp, color = colors.onSurface, modifier = Modifier.weight(1f))
                    Text("PID ${o.int("pid")}", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
                    Spacer(Modifier.width(10.dp))
                    Text("${fmt(o.dbl("util_pct"), 1)}%", fontSize = 13.sp, fontWeight = FontWeight.Medium, color = colors.onSurface)
                }
            }
        }
        val knobs = s.objOrNull("knobs")
        val caps = s.objOrNull("capabilities")
        Text(
            "说明：${caps?.str("note", "") ?: ""}",
            fontSize = 11.sp,
            color = colors.onSurfaceVariantSummary,
        )
    }
}

@Composable
private fun ModelSection(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val colors = MiuixTheme.colorScheme
    val model = s.objOrNull("model")
    SectionCard(title = "算法小模型") {
        if (model == null) {
            Text("模型状态尚未生成（等待首个采样周期）", fontSize = 13.sp, color = colors.onSurfaceVariantSummary)
            return@SectionCard
        }
        val ready = model.bool("ready")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Tag(if (ready) "ONNX Runtime 就绪" else "未就绪", color = if (ready) OK_COLOR else WARN_COLOR, contentColor = Color.White)
            Tag(model.str("version", "?"), color = colors.surfaceContainerHigh, contentColor = colors.onSurfaceContainerHigh)
            if (model.bool("warmup")) Tag("预热中：规则兜底", color = SOC_COLOR, contentColor = Color.Black)
        }
        Text(model.str("backbone", ""), fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
        model.str("error", "").takeIf { it.isNotEmpty() }?.let {
            Text("模型错误：$it", fontSize = 12.sp, color = WARN_COLOR)
        }
        val samples = model.int("samples", 0)
        val updates = model.int("updates", 0)
        Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
            MiniStat("在线样本", "$samples")
            MiniStat("梯度更新", "$updates")
            MiniStat("经验回放", "${model.int("replay_size", 0)}/64")
            MiniStat("推理耗时", "${fmt(model.dblOrNull("infer_us"), 0)} µs")
            MiniStat("Loss 均值", fmt(model.dblOrNull("loss_ema"), 4))
            MiniStat("最近 Loss", fmt(model.dblOrNull("last_loss"), 4))
        }
        val probs = model.arr("last_probs").mapNotNull { (it as? kotlinx.serialization.json.JsonPrimitive)?.content?.toDoubleOrNull() }
        if (probs.size == 5) {
            Text("输出层 5 档概率（离线预训练初值 + Rust 在线 SGD 微调）", fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                probs.forEachIndexed { idx, p ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(LEVEL_NAMES[idx + 1] ?: "${idx + 1}", fontSize = 12.sp, color = colors.onSurface, modifier = Modifier.width(74.dp))
                        LinearProgressIndicator(progress = { p.toFloat().coerceIn(0f, 1f) }, modifier = Modifier.weight(1f).height(6.dp))
                        Spacer(Modifier.width(8.dp))
                        Text(String.format(Locale.US, "%.3f", p), fontSize = 12.sp, color = colors.onSurfaceVariantSummary, modifier = Modifier.width(50.dp), textAlign = TextAlign.End)
                    }
                }
            }
        }
        Button(
            onClick = { onSend(buildJsonObject { put("cmd", "reset_model") }) },
            colors = ButtonDefaults.buttonColors(),
        ) { Text("重置在线模型为预训练初值", fontSize = 13.sp) }
    }
}

@Composable
private fun MiniStat(label: String, value: String) {
    val colors = MiuixTheme.colorScheme
    Column {
        Text(label, fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
        Text(value, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = colors.onSurface)
    }
}

@Composable
private fun KnobsSection(s: JsonObject) {
    val colors = MiuixTheme.colorScheme
    val knobs = s.objOrNull("knobs")
    SectionCard(title = "当前生效的可控旋钮") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Tag("电源模式：${OVERLAY_NAMES[knobs?.str("overlay", "") ?: ""] ?: knobs?.str("overlay", "-")}", color = colors.primaryContainer, contentColor = colors.onPrimaryContainer)
            Tag(if (knobs?.bool("ecoqos") == true) "NPU 活跃进程效率模式：开" else "NPU 活跃进程效率模式：关", color = colors.surfaceContainerHigh, contentColor = colors.onSurfaceContainerHigh)
        }
        Text(
            "档位 1–2 → 节能电源模式 + 对 NPU 活跃进程施加 EcoQoS；3 → 平衡；4–5 → 性能。若原基础电源方案不是“平衡”，程序会临时切到“平衡”承载叠加层，退出时恢复原方案并解除效率模式。",
            fontSize = 12.sp,
            color = colors.onSurfaceVariantSummary,
        )
    }
}

@Composable
private fun AlertsSection(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val colors = MiuixTheme.colorScheme
    val alerts = s.arr("alerts")
    SectionCard(title = "告警与事件（${alerts.size}）", trailing = {
        TextButton(
            text = "清空",
            onClick = { onSend(buildJsonObject { put("cmd", "clear_alerts") }) },
            enabled = alerts.isNotEmpty(),
        )
    }) {
        if (alerts.isEmpty()) {
            Text("暂无告警，系统运行正常", fontSize = 13.sp, color = OK_COLOR)
        } else {
            alerts.takeLast(8).reversed().forEach { a ->
                val o = a as? JsonObject ?: return@forEach
                val sev = o.str("severity", "info")
                val color = when (sev) {
                    "error" -> WARN_COLOR
                    "warn" -> SOC_COLOR
                    else -> colors.primary
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(8.dp).clip(CircleShape).background(color))
                    Spacer(Modifier.width(8.dp))
                    Text("[${o.str("source", "core")}] ${o.str("message", "")}", fontSize = 13.sp, color = colors.onSurface)
                }
            }
        }
    }
}

@Composable
private fun SettingsSection(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val colors = MiuixTheme.colorScheme
    val st = s.objOrNull("settings") ?: return
    val backend = st.str("backend", "real")
    val theme = st.str("theme", "system")
    val interval = st.int("sample_interval_ms", 1000)
    SectionCard(title = "设置") {
        SettingRow("开机自启", "写入当前用户启动项（HKCU\\...\\Run）") {
            Switch(checked = st.bool("autostart"), onCheckedChange = { v ->
                onSend(buildJsonObject { put("cmd", "set_settings"); put("autostart", v) })
            })
        }
        HorizontalDivider(color = colors.dividerLine)
        SettingRow("关闭窗口时最小化到托盘", "关闭后继续在后台采样与调控，通过托盘图标退出") {
            Switch(checked = st.bool("minimize_to_tray", true), onCheckedChange = { v ->
                onSend(buildJsonObject { put("cmd", "set_settings"); put("minimize_to_tray", v) })
            })
        }
        HorizontalDivider(color = colors.dividerLine)
        SettingRow("写入采样日志", "JSONL 追加写入数据目录 logs/nputune.jsonl") {
            Switch(checked = st.bool("log_samples", true), onCheckedChange = { v ->
                onSend(buildJsonObject { put("cmd", "set_settings"); put("log_samples", v) })
            })
        }
        HorizontalDivider(color = colors.dividerLine)
        Text("主题", fontSize = 13.sp, color = colors.onSurface)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((key, label) in listOf("system" to "跟随系统", "light" to "浅色", "dark" to "深色")) {
                ChoiceButton(label, selected = theme == key) {
                    onSend(buildJsonObject { put("cmd", "set_settings"); put("theme", key) })
                }
            }
        }
        HorizontalDivider(color = colors.dividerLine)
        Text("采样周期", fontSize = 13.sp, color = colors.onSurface)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((ms, label) in listOf(500 to "500 ms", 1000 to "1 秒", 2000 to "2 秒", 5000 to "5 秒")) {
                ChoiceButton(label, selected = interval == ms) {
                    onSend(buildJsonObject { put("cmd", "set_settings"); put("sample_interval_ms", ms) })
                }
            }
        }
        HorizontalDivider(color = colors.dividerLine)
        SettingRow("数据后端", "real 读取真实 Windows 指标；mock 使用合成负载（便于演示/无 NPU 机器）") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ChoiceButton("真实", selected = backend == "real") {
                    onSend(buildJsonObject { put("cmd", "set_backend"); put("backend", "real") })
                }
                ChoiceButton("模拟", selected = backend == "mock") {
                    onSend(buildJsonObject { put("cmd", "set_backend"); put("backend", "mock") })
                }
            }
        }
        if (backend == "mock") {
            Text("模拟场景", fontSize = 13.sp, color = colors.onSurface)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                for ((key, label) in listOf("idle" to "空闲", "light" to "轻载", "heavy" to "重载", "burst" to "突发", "thermal" to "过热")) {
                    ChoiceButton(label, selected = st.str("mock_scenario") == key) {
                        onSend(buildJsonObject { put("cmd", "set_mock_scenario"); put("scenario", key) })
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingRow(title: String, subtitle: String, trailing: @Composable () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 14.sp, color = MiuixTheme.colorScheme.onSurface)
            Text(subtitle, fontSize = 11.sp, color = MiuixTheme.colorScheme.onSurfaceVariantSummary)
        }
        Spacer(Modifier.width(12.dp))
        trailing()
    }
}

@Composable
private fun ChoiceButton(label: String, selected: Boolean, onClick: () -> Unit) {
    val colors = MiuixTheme.colorScheme
    TextButton(
        text = label,
        onClick = onClick,
        colors = ButtonDefaults.textButtonColors(
            color = if (selected) colors.primary else colors.surfaceContainerHigh,
            textColor = if (selected) colors.onPrimary else colors.onSurface,
        ),
    )
}

@Composable
private fun PluginSection(s: JsonObject) {
    val colors = MiuixTheme.colorScheme
    val plugins = s.arr("plugins")
    val warnings = s.arr("warnings")
    SectionCard(title = "插件（${plugins.size}）") {
        plugins.forEach { p ->
            val o = p as? JsonObject ?: return@forEach
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Tag(o.str("id", "?"), color = colors.primaryContainer, contentColor = colors.onPrimaryContainer)
                    Text("${o.str("name", "")} v${o.str("version", "")}", fontSize = 14.sp, fontWeight = FontWeight.Medium, color = colors.onSurface)
                }
                Text(o.str("description", ""), fontSize = 12.sp, color = colors.onSurfaceVariantSummary)
                Text("能力：" + o.arr("capabilities").joinToString("  ") { it.toString().trim('"') }, fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
                Text("可控旋钮：" + o.arr("knobs").joinToString("；") { it.toString().trim('"') }, fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
            }
        }
        warnings.forEach { w ->
            Text("提示：${w.toString().trim('"')}", fontSize = 11.sp, color = SOC_COLOR)
        }
        Text("版本 v${s.str("version", "?")} · 配置与日志位于数据目录（%APPDATA%\\NPUTune）", fontSize = 11.sp, color = colors.onSurfaceVariantSummary)
    }
}

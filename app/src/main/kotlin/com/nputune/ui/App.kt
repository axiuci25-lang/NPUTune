package com.nputune.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nputune.CoreClient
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
import top.yukonga.miuix.kmp.basic.RangeSlider
import top.yukonga.miuix.kmp.basic.Slider
import top.yukonga.miuix.kmp.basic.SliderDefaults
import top.yukonga.miuix.kmp.basic.Switch
import top.yukonga.miuix.kmp.basic.SwitchDefaults
import top.yukonga.miuix.kmp.theme.ColorSchemeMode
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.ThemeController
import java.util.Locale

// ============================================================================
// 设计系统：沿用 CTFkit 最初版本（v1.8 经典 Miuix）的界面语言
//   纯黑背景 + #242424 圆角卡片 + 白/浅灰文字 + 蓝色强调
//   + 彩色方向徽标 + 居中顶栏 + 左侧 NavigationRail 导航。
// ============================================================================

data class Palette(
    val dark: Boolean,
    val bg: Color,
    val bgElevated: Color,
    val surface: Color,
    val surfaceHover: Color,
    val surfaceHigh: Color,
    val text: Color,
    val subText: Color,
    val placeholder: Color,
    val accent: Color,
    val accent2: Color,
    val selectedBg: Color,
    val cardBorder: Color,
    val success: Color,
    val warning: Color,
    val danger: Color,
)

val DarkPalette = Palette(
    dark = true,
    bg = Color(0xFF000000),
    bgElevated = Color(0xFF000000),
    surface = Color(0xFF242424),
    surfaceHover = Color(0xFF2E2E2E),
    surfaceHigh = Color(0xFF2B2B2B),
    text = Color(0xFFECEEF1),
    subText = Color(0xFFB4BAC3),
    placeholder = Color(0xFF7C828C),
    accent = Color(0xFF8AB4F8),
    accent2 = Color(0xFF9ECE6A),
    selectedBg = Color(0xFF1E2530),
    cardBorder = Color(0xFF3B414B),
    success = Color(0xFF3FB68B),
    warning = Color(0xFFE3B341),
    danger = Color(0xFFFF7B72),
)

val LightPalette = Palette(
    dark = false,
    bg = Color(0xFFF5F6F8),
    bgElevated = Color(0xFFF5F6F8),
    surface = Color(0xFFFFFFFF),
    surfaceHover = Color(0xFFF0F2F5),
    surfaceHigh = Color(0xFFF0F2F5),
    text = Color(0xFF1A1C20),
    subText = Color(0xFF525862),
    placeholder = Color(0xFF878D97),
    accent = Color(0xFF2F6FED),
    accent2 = Color(0xFF4C7A34),
    selectedBg = Color(0xFFE6EEFD),
    cardBorder = Color(0xFFC2C8D2),
    success = Color(0xFF2F8F6E),
    warning = Color(0xFFB7791F),
    danger = Color(0xFFC0453A),
)

val LocalPalette = staticCompositionLocalOf { DarkPalette }

enum class Tab(val label: String, val pageTitle: String) {
    Overview("总览", "实时总览"),
    Power("功耗", "功耗与档位"),
    Model("模型", "算法小模型"),
    Settings("设置", "设置与插件"),
}

private val LEVEL_NAMES = mapOf(1 to "1 极省电", 2 to "2 省电", 3 to "3 均衡", 4 to "4 性能", 5 to "5 满血")
private val LEVEL_SHORT = mapOf(1 to "极省电", 2 to "省电", 3 to "均衡", 4 to "性能", 5 to "满血")
private val SOURCE_NAMES = mapOf(
    "manual" to "手动",
    "model" to "小模型决策",
    "heuristic-warmup" to "规则预热（模型学习中）",
    "heuristic" to "规则引擎",
    "heuristic-no-model" to "规则引擎（无模型）",
    "fallback" to "异常回退",
    "thermal-guard" to "温度保护强制降档",
    "init" to "初始化",
    "model+power_target" to "小模型决策 + 功耗目标",
    "manual+power_target" to "手动 + 功耗目标",
    "heuristic+power_target" to "规则引擎 + 功耗目标",
    "heuristic-warmup+power_target" to "规则预热 + 功耗目标",
    "heuristic-no-model+power_target" to "规则引擎 + 功耗目标",
    "fallback+power_target" to "异常回退 + 功耗目标",
    "thermal-guard+power_target" to "温度保护 + 功耗目标",
)

private fun sourceLabel(src: String): String {
    SOURCE_NAMES[src]?.let { return it }
    if (src.endsWith("+power_target")) {
        val base = src.removeSuffix("+power_target")
        return (SOURCE_NAMES[base] ?: base) + " + 功耗目标"
    }
    return src.ifBlank { "—" }
}

private fun fmt(v: Double?, digits: Int = 1): String =
    if (v == null) "N/A" else String.format(Locale.US, "%.${digits}f", v)

// ============================================================================
// 基础组件（细描边卡片、按钮、标签、状态点）
// ============================================================================

/** 全屏背景：与 CTFkit 经典版一致，使用纯色底（深色 #000000 / 浅色 #F5F6F8）。 */
@Composable
private fun AppBackground(content: @Composable () -> Unit) {
    val p = LocalPalette.current
    Box(Modifier.fillMaxSize().background(p.bg)) { content() }
}

@Composable
private fun Txt(
    text: String,
    color: Color,
    size: Int = 13,
    weight: FontWeight = FontWeight.Normal,
    modifier: Modifier = Modifier,
    letterSpacing: Float = 0f,
    maxLines: Int = Int.MAX_VALUE,
    lineHeight: TextUnit = TextUnit.Unspecified,
    textAlign: TextAlign = TextAlign.Start,
) {
    BasicText(
        text = text,
        modifier = modifier,
        style = TextStyle(
            color = color,
            fontSize = size.sp,
            fontWeight = weight,
            letterSpacing = letterSpacing.sp,
            lineHeight = lineHeight,
            textAlign = textAlign,
        ),
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
    )
}

/** CTFkit 经典卡片：16dp 圆角 + #242424 深灰底，无描边。 */
@Composable
private fun TechCard(
    modifier: Modifier = Modifier,
    padding: PaddingValues = PaddingValues(18.dp),
    borderAccent: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalPalette.current
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(16.dp))
            .background(p.surface)
            .padding(padding),
        content = content,
    )
}

/** CTFkit 方向徽标式圆角方块：20% 同色底 + 1.5dp 彩边 + 粗体缩写。 */
@Composable
private fun ColorBadge(text: String, color: Color, size: Dp = 38.dp) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier = Modifier
            .size(size)
            .clip(shape)
            .background(color.copy(alpha = 0.20f))
            .border(1.5.dp, color, shape),
        contentAlignment = Alignment.Center,
    ) {
        Txt(
            text = text,
            color = color,
            size = if (text.length >= 3) (size.value * 0.26f).toInt() else (size.value * 0.34f).toInt(),
            weight = FontWeight.Bold,
            maxLines = 1,
        )
    }
}

enum class UiButtonKind { Primary, Secondary, Ghost, Danger }

@Composable
private fun UiButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: UiButtonKind = UiButtonKind.Primary,
    enabled: Boolean = true,
    compact: Boolean = false,
) {
    val p = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val pressed by interaction.collectIsPressedAsState()
    val pressScale by animateFloatAsState(
        targetValue = if (pressed && enabled) 0.97f else 1f,
        animationSpec = spring(dampingRatio = 0.55f, stiffness = Spring.StiffnessMediumLow),
        label = "btnPress",
    )
    val shape = RoundedCornerShape(if (compact) 10.dp else 12.dp)
    val alpha by animateFloatAsState(if (enabled) 1f else 0.4f, tween(140), label = "btnAlpha")
    val baseBg by animateColorAsState(
        when (kind) {
            UiButtonKind.Primary -> if (hovered) p.accent.copy(alpha = 0.88f) else p.accent
            UiButtonKind.Secondary -> if (hovered) p.surfaceHover else p.surfaceHigh
            UiButtonKind.Ghost -> if (hovered) p.surfaceHigh else Color.Transparent
            UiButtonKind.Danger -> if (hovered) p.danger.copy(alpha = 0.22f) else p.danger.copy(alpha = 0.14f)
        },
        tween(140),
        label = "btnBg",
    )
    val textColor = when (kind) {
        UiButtonKind.Primary -> if (p.dark) Color(0xFF08111F) else Color.White
        UiButtonKind.Secondary -> p.text
        UiButtonKind.Ghost -> if (hovered) p.text else p.subText
        UiButtonKind.Danger -> p.danger
    }
    val hPad = if (compact) 13.dp else 18.dp
    val vPad = if (compact) 7.dp else 10.dp
    Box(
        modifier = modifier
            .graphicsLayer { this.alpha = alpha; scaleX = pressScale; scaleY = pressScale }
            .clip(shape)
            .background(baseBg)
            .clickable(interactionSource = interaction, indication = null, enabled = enabled, onClick = onClick)
            .padding(horizontal = hPad, vertical = vPad),
        contentAlignment = Alignment.Center,
    ) {
        Txt(
            text = text,
            color = textColor,
            size = if (compact) 13 else 14,
            weight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}

@Composable
private fun Pill(text: String, color: Color = LocalPalette.current.accent, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(8.dp)
    Box(
        modifier = modifier
            .clip(shape)
            .background(color.copy(alpha = 0.16f))
            .padding(horizontal = 8.dp, vertical = 3.dp),
        contentAlignment = Alignment.Center,
    ) {
        Txt(text, color = color, size = 11, weight = FontWeight.Medium, maxLines = 1)
    }
}

@Composable
private fun SectionHeader(
    title: String,
    subtitle: String = "",
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
) {
    val p = LocalPalette.current
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Txt(title, color = p.text, size = 17, weight = FontWeight.SemiBold)
            if (subtitle.isNotBlank()) {
                Spacer(Modifier.height(4.dp))
                Txt(subtitle, color = p.subText, size = 13, lineHeight = 19.sp)
            }
        }
        if (trailing != null) trailing()
    }
}

@Composable
private fun PageHeader(eyebrow: String, title: String, subtitle: String) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxWidth()) {
        Txt(title, color = p.text, size = 24, weight = FontWeight.SemiBold)
        Spacer(Modifier.height(6.dp))
        Txt(subtitle, color = p.subText, size = 13, lineHeight = 20.sp)
    }
}

/** 静态圆点（不做常驻无限动画，避免 60fps 持续重绘占用 GPU/CPU）。 */
@Composable
private fun PulseDot(color: Color, size: Dp = 5.dp) {
    Box(Modifier.size(size).clip(RoundedCornerShape(999.dp)).background(color))
}

@Composable
private fun StatusChip(text: String, color: Color, pulse: Boolean = false) {
    val p = LocalPalette.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (pulse) PulseDot(color, size = 5.dp) else Box(Modifier.size(5.dp).clip(RoundedCornerShape(999.dp)).background(color))
        Spacer(Modifier.width(6.dp))
        Txt(text, color = p.subText, size = 12, maxLines = 1)
    }
}

/** 横向进度条：纯色填充，与 CTFkit 经典版的克制色块一致。 */
@Composable
private fun ProgressBar(fraction: Float, modifier: Modifier = Modifier, height: Dp = 6.dp, color: Color? = null) {
    val p = LocalPalette.current
    val f by animateFloatAsState(fraction.coerceIn(0f, 1f), tween(500), label = "barFill")
    val fill = color ?: p.accent
    Box(
        modifier.fillMaxWidth().height(height).clip(RoundedCornerShape(999.dp))
            .background(if (p.dark) Color(0xFF3A3A3A) else Color(0xFFE3E6EB))
    ) {
        if (f > 0f) {
            Box(
                Modifier
                    .fillMaxHeight()
                    .fillMaxWidth(f)
                    .clip(RoundedCornerShape(999.dp))
                    .background(fill)
            )
        }
    }
}

/** 统计条里的单格：小色点 + 标签 + 大数字 + 单位/提示。 */
@Composable
private fun StatCell(
    label: String,
    value: String,
    unit: String,
    hint: String,
    color: Color,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalette.current
    Column(modifier.padding(horizontal = 18.dp, vertical = 15.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(7.dp).clip(RoundedCornerShape(2.dp)).background(color))
            Spacer(Modifier.width(8.dp))
            Txt(label, color = p.subText, size = 13)
        }
        Spacer(Modifier.height(8.dp))
        Row(verticalAlignment = Alignment.Bottom) {
            Txt(value, color = p.text, size = 26, weight = FontWeight.SemiBold, maxLines = 1)
            Spacer(Modifier.width(5.dp))
            Txt(unit, color = p.placeholder, size = 12, modifier = Modifier.padding(bottom = 4.dp), maxLines = 1)
        }
        Spacer(Modifier.height(4.dp))
        Txt(hint, color = p.subText, size = 12, maxLines = 1)
    }
}

@Composable
private fun AccentSliderColors() = SliderDefaults.sliderColors(
    foregroundColor = LocalPalette.current.accent,
    backgroundColor = if (LocalPalette.current.dark) Color(0xFF454545) else Color(0xFFD9DEE6),
    thumbColor = Color.White,
    keyPointColor = LocalPalette.current.accent,
    keyPointForegroundColor = Color.White,
)

@Composable
private fun AccentSwitchColors() = SwitchDefaults.switchColors(
    checkedThumbColor = Color.White,
    uncheckedThumbColor = Color.White.copy(alpha = 0.92f),
    checkedTrackColor = LocalPalette.current.accent,
    uncheckedTrackColor = if (LocalPalette.current.dark) Color(0xFF555A62) else Color(0xFFB8BEC8),
)

// ============================================================================
// 应用外壳：侧栏 + 顶栏 + 内容页
// ============================================================================

@Composable
fun NpuTuneApp(exePath: String, dataDir: String) {
    var snap by remember { mutableStateOf<JsonObject?>(null) }
    var history by remember { mutableStateOf<List<HistoryPoint>>(emptyList()) }
    var errorText by remember { mutableStateOf<String?>(null) }

    fun accept(s: JsonObject) {
        snap = s
        val e = s["error"]
        val tick = s.int("tick", 0)
        val last = history.lastOrNull()
        if (e == null && tick > 0 && tick != last?.seq) {
            val ts = s.dbl("sample_ts", s.dbl("last_tick_ms", s.dbl("ts", 0.0))).toLong()
            val npu = s.objOrNull("npu")
            val power = s.objOrNull("power")
            val thermal = s.objOrNull("thermal")
            val sys = s.objOrNull("system")
            val lvl = s.objOrNull("level")?.int("current", 3) ?: 3
            val p = HistoryPoint(
                seq = tick,
                ts = ts,
                npuUtil = npu?.dbl("util_pct") ?: 0.0,
                packageW = power?.dblOrNull("package_w") ?: power?.dblOrNull("soc_w") ?: 0.0,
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
    val systemDark = isSystemInDarkTheme()
    val dark = when (theme) {
        "light" -> false
        "dark" -> true
        else -> systemDark
    }
    val palette = if (dark) DarkPalette else LightPalette

    MiuixTheme(controller = controller) {
        CompositionLocalProvider(LocalPalette provides palette) {
            var tab by remember {
                mutableStateOf(
                    runCatching { Tab.valueOf(System.getProperty("nputune.tab", "Overview")) }
                        .getOrDefault(Tab.Overview)
                )
            }
            val s = snap
            AppBackground {
                Column(Modifier.fillMaxSize()) {
                    AppTopBar(s)
                    Row(Modifier.weight(1f).fillMaxWidth()) {
                        AppSidebar(tab = tab, onSelect = { tab = it })
                        Column(Modifier.weight(1f).fillMaxHeight().padding(start = 24.dp, end = 24.dp, bottom = 16.dp)) {
                            if (s == null) {
                                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                    Txt("正在连接 Rust 核心…", color = palette.subText, size = 14)
                                }
                            } else {
                                if (errorText != null) {
                                    Box(
                                        Modifier
                                            .fillMaxWidth()
                                            .padding(bottom = 12.dp)
                                            .clip(RoundedCornerShape(12.dp))
                                            .background(palette.danger.copy(alpha = 0.16f))
                                            .padding(horizontal = 14.dp, vertical = 10.dp)
                                    ) {
                                        Txt("操作失败：$errorText", color = palette.danger, size = 13)
                                    }
                                }
                                val pageScroll = remember(tab) { ScrollState(0) }
                                Column(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .verticalScroll(pageScroll)
                                        .padding(end = 4.dp, bottom = 8.dp),
                                    verticalArrangement = Arrangement.spacedBy(14.dp),
                                ) {
                                    if (s["error"] != null) {
                                        TechCard {
                                            Txt("核心错误：${s["error"].toString()}", color = palette.danger, size = 14)
                                        }
                                    } else {
                                        when (tab) {
                                            Tab.Overview -> OverviewPage(s, history, exePath, dataDir, onSend = ::send)
                                            Tab.Power -> PowerPage(s, onSend = ::send)
                                            Tab.Model -> ModelPage(s, onSend = ::send)
                                            Tab.Settings -> SettingsPage(s, onSend = ::send)
                                        }
                                    }
                                    Spacer(Modifier.height(4.dp))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** 居中顶栏：与 CTFkit 经典版一致 —— 标题 + 灰色副标题，无额外控件。 */
@Composable
private fun AppTopBar(snap: JsonObject?) {
    val p = LocalPalette.current
    val version = snap?.str("version", "0.3.1") ?: "0.3.1"
    Column(
        Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Txt("NPUTune", color = p.text, size = 24, weight = FontWeight.SemiBold)
        Spacer(Modifier.height(4.dp))
        Txt("Intel NPU 功耗调控 · Compose Multiplatform + Miuix · v$version", color = p.subText, size = 12)
    }
}

@Composable
private fun AppSidebar(tab: Tab, onSelect: (Tab) -> Unit) {
    val p = LocalPalette.current
    Column(
        Modifier.width(228.dp).fillMaxHeight().padding(horizontal = 16.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Tab.entries.forEach { t ->
            SidebarNavItem(t, selected = tab == t) { onSelect(t) }
        }
    }
}

/** 左侧 NavigationRail 导航项：选中项为 #242424 圆角胶囊，图标与文字均为白色。 */
@Composable
private fun SidebarNavItem(tab: Tab, selected: Boolean, onClick: () -> Unit) {
    val p = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val pressed by interaction.collectIsPressedAsState()
    val shape = RoundedCornerShape(18.dp)
    val bg by animateColorAsState(
        when {
            selected -> p.surface
            hovered -> p.surface.copy(alpha = 0.55f)
            else -> Color.Transparent
        },
        tween(140),
        label = "navBg",
    )
    val pressScale by animateFloatAsState(
        targetValue = if (pressed) 0.98f else 1f,
        animationSpec = spring(dampingRatio = 0.55f, stiffness = Spring.StiffnessMediumLow),
        label = "navPress",
    )
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .graphicsLayer { scaleX = pressScale; scaleY = pressScale }
            .clip(shape)
            .background(bg)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 17.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        NavIcon(tab)
        Spacer(Modifier.width(18.dp))
        Txt(
            tab.label,
            color = p.text,
            size = 17,
            weight = if (selected) FontWeight.Medium else FontWeight.Normal,
            maxLines = 1,
        )
    }
}

@Composable
private fun NavIcon(tab: Tab) {
    val c = LocalPalette.current.text
    Canvas(Modifier.size(22.dp)) {
        val s = size.minDimension
        when (tab) {
            Tab.Overview -> {
                val b = s * 0.40f
                val gap = s * 0.10f
                val r = CornerRadius(s * 0.07f, s * 0.07f)
                drawRoundRect(c, Offset(0f, 0f), Size(b, b), r)
                drawRoundRect(c, Offset(s - b, 0f), Size(b, b), r)
                drawRoundRect(c, Offset(0f, s - b), Size(b, b), r)
                drawRoundRect(c, Offset(s - b, s - b), Size(b, b), r)
            }
            Tab.Power -> {
                val path = Path().apply {
                    moveTo(s * 0.58f, s * 0.02f)
                    lineTo(s * 0.16f, s * 0.58f)
                    lineTo(s * 0.45f, s * 0.58f)
                    lineTo(s * 0.38f, s * 0.98f)
                    lineTo(s * 0.84f, s * 0.40f)
                    lineTo(s * 0.54f, s * 0.40f)
                    close()
                }
                drawPath(path, c)
            }
            Tab.Model -> {
                val sw = s * 0.075f
                val r = s * 0.13f
                drawLine(c, Offset(s * 0.24f, s * 0.26f), Offset(s * 0.76f, s * 0.26f), sw)
                drawLine(c, Offset(s * 0.24f, s * 0.26f), Offset(s * 0.34f, s * 0.74f), sw)
                drawLine(c, Offset(s * 0.76f, s * 0.26f), Offset(s * 0.66f, s * 0.74f), sw)
                drawLine(c, Offset(s * 0.34f, s * 0.74f), Offset(s * 0.66f, s * 0.74f), sw)
                drawCircle(c, r, Offset(s * 0.22f, s * 0.24f))
                drawCircle(c, r, Offset(s * 0.78f, s * 0.24f))
                drawCircle(c, r, Offset(s * 0.32f, s * 0.78f))
                drawCircle(c, r, Offset(s * 0.68f, s * 0.78f))
            }
            Tab.Settings -> {
                val cx = s / 2f
                val cy = s / 2f
                drawCircle(c, s * 0.30f, Offset(cx, cy), style = Stroke(s * 0.13f))
                for (i in 0 until 8) {
                    val a = Math.toRadians((i * 45).toDouble())
                    val dx = kotlin.math.cos(a).toFloat()
                    val dy = kotlin.math.sin(a).toFloat()
                    drawLine(
                        c,
                        Offset(cx + dx * s * 0.38f, cy + dy * s * 0.38f),
                        Offset(cx + dx * s * 0.50f, cy + dy * s * 0.50f),
                        strokeWidth = s * 0.13f,
                        cap = StrokeCap.Round,
                    )
                }
            }
        }
    }
}

/** 概览条：与 CTFkit 经典工作台顶部的「概览 方向 … 工具 …」统计条同款。 */
@Composable
private fun StatusStrip(s: JsonObject) {
    val p = LocalPalette.current
    val mode = s.str("mode", "smart")
    val backend = s.str("backend", "-")
    val level = s.objOrNull("level")?.int("current", 3) ?: 3
    val alerts = s.arr("alerts").size
    Box(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(p.surface)
            .padding(horizontal = 16.dp, vertical = 13.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(22.dp)) {
            Txt("概览", color = p.text, size = 14, weight = FontWeight.Medium)
            Txt("模式 ${if (mode == "smart") "智能" else "手动"}", color = p.text, size = 13)
            Txt("当前 ${LEVEL_NAMES[level] ?: "$level 档"}", color = p.text, size = 13)
            Txt("后端 ${if (backend == "mock") "模拟" else "真实"}", color = p.text, size = 13)
            Txt("告警 ${alerts} 条", color = if (alerts > 0) p.warning else p.text, size = 13)
            Spacer(Modifier.weight(1f))
            Txt("Rust 核心在线", color = p.subText, size = 12)
        }
    }
}

// ============================================================================
// 总览页
// ============================================================================

/// 把后端返回的处理器限制档对象转成简短文案，例如「CPU≤20% + 核心≤25% + 睿频关」
private fun cpuCapText(cap: JsonObject?): String? {
    if (cap == null) return null
    val max = cap.intOrNull("max_pct") ?: return null
    val cores = cap.intOrNull("cores_pct") ?: 100
    val boost = cap.intOrNull("boost_mode") ?: 2
    val parts = ArrayList<String>()
    parts += "CPU≤$max%"
    if (cores < 100) parts += "核心≤$cores%"
    if (boost == 0) parts += "睿频关"
    return parts.joinToString(" + ")
}

@Composable
private fun OverviewPage(s: JsonObject, history: List<HistoryPoint>, exePath: String, dataDir: String, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val npu = s.objOrNull("npu")
    val power = s.objOrNull("power")
    val thermal = s.objOrNull("thermal")
    val sys = s.objOrNull("system")
    val level = s.objOrNull("level")
    val model = s.objOrNull("model")
    val npuPresent = npu?.bool("present") ?: false
    val util = npu?.dbl("util_pct") ?: 0.0
    val packageW = power?.dblOrNull("package_w") ?: power?.dblOrNull("soc_w")
    val coresW = power?.dblOrNull("cores_w") ?: power?.dblOrNull("cpu_w")
    val graphicsW = power?.dblOrNull("graphics_w")
    val dramW = power?.dblOrNull("dram_w")
    val temp = thermal?.dblOrNull("temp_c")
    val wall = thermal?.dbl("temp_wall_c", 80.0) ?: 80.0
    val mode = s.str("mode", "smart")
    val curLevel = level?.int("current", 3) ?: 3
    val source = level?.str("source", "") ?: ""
    val heuristic = level?.int("heuristic", 3) ?: 3
    val suggested = level?.intOrNull("model_suggested")
    val ac = sys?.bool("on_ac") ?: true
    val bat = sys?.dblOrNull("battery_pct")
    val load = s.objOrNull("load")
    val loadName = load?.str("name", "—") ?: "—"
    val loadHint = load?.str("hint", "") ?: ""
    val modelDevice = model?.str("device", "") ?: ""
    val modelOnNpu = model?.bool("ready") == true && modelDevice.contains("NPU")
    val npuHint = when {
        !npuPresent -> "未检测到 NPU"
        modelOnNpu -> "AI Boost · GRU 模型在 NPU 推理"
        else -> "Intel AI Boost"
    }

    PageHeader(
        eyebrow = "Overview",
        title = "实时总览",
        subtitle = "NPU / CPU 封装功耗（RAPL Package）/ GPU 与视频引擎负载 / 热区温度；GRU 小模型结合 6 类负载识别在设定区间内自动选档，只在当前电源方案上直接控处理器频率/睿频/核心上限与进程效率模式，不切换电源方案，不改亮度/息屏/睡眠。",
    )

    StatusStrip(s)

    // 统计条：深灰圆角卡片内 4 栏（窄窗 2×2）
    val statsShape = RoundedCornerShape(16.dp)
    BoxWithConstraints(
        Modifier.fillMaxWidth().clip(statsShape).background(p.surface)
    ) {
        val narrow = maxWidth < 720.dp
        if (narrow) {
            Column {
                Row(Modifier.fillMaxWidth()) {
                    StatCell("NPU 利用率", fmt(util, 2), "%", npuHint, p.accent, Modifier.weight(1f))
                    Box(Modifier.width(1.dp).height(92.dp).background(p.cardBorder.copy(alpha = 0.7f)))
                    StatCell("CPU 封装功耗", fmt(packageW, 2), "W", "RAPL Package · 整包", p.accent2, Modifier.weight(1f))
                }
                Box(Modifier.fillMaxWidth().height(1.dp).background(p.cardBorder.copy(alpha = 0.7f)))
                Row(Modifier.fillMaxWidth()) {
                    StatCell("温度（热区）", fmt(temp, 1), "°C", "温度墙 ${fmt(wall, 0)} °C", p.warning, Modifier.weight(1f))
                    Box(Modifier.width(1.dp).height(92.dp).background(p.cardBorder.copy(alpha = 0.7f)))
                    StatCell("CPU 利用率", fmt(sys?.dblOrNull("cpu_pct"), 1), "%", if (ac) "插电 · 电池 ${fmt(bat, 0)}%" else "电池供电 ${fmt(bat, 0)}%", p.success, Modifier.weight(1f))
                }
            }
        } else {
            Row(Modifier.fillMaxWidth().height(96.dp)) {
                StatCell("NPU 利用率", fmt(util, 2), "%", npuHint, p.accent, Modifier.weight(1f))
                VDivider()
                StatCell("CPU 封装功耗", fmt(packageW, 2), "W", "RAPL Package · 整机 CPU 封装", p.accent2, Modifier.weight(1f))
                VDivider()
                StatCell("温度（热区）", fmt(temp, 1), "°C", "温度墙 ${fmt(wall, 0)} °C", p.warning, Modifier.weight(1f))
                VDivider()
                StatCell("CPU 利用率", fmt(sys?.dblOrNull("cpu_pct"), 1), "%", if (ac) "插电 · 电池 ${fmt(bat, 0)}%" else "电池供电 ${fmt(bat, 0)}%", p.success, Modifier.weight(1f))
            }
        }
    }

    if (npuPresent && modelOnNpu) {
        Spacer(Modifier.height(8.dp))
        val intervalS = ((s.objOrNull("settings")?.int("sample_interval_ms", 3000) ?: 3000) / 1000.0)
        val inferUs = model?.dblOrNull("last_infer_us") ?: model?.dbl("infer_us", 0.0) ?: 0.0
        val runCount = model?.int("infer_count", 0) ?: 0
        Txt(
            "NPU 读数说明：GRU 小模型确实运行在 NPU（${modelDevice}），每个采样周期（约 ${fmt(intervalS, 1)} s）只在 NPU 上推理约 ${fmt(inferUs, 0)} µs（本进程已完成 $runCount 次），其余时间 NPU 空闲，所以平均占用率常显示 0.00%；这是如实读数，不是模型跑在 GPU——本应用未安装 GPU 推理插件，GPU 3D 占用主要来自界面渲染。",
            color = p.placeholder,
            size = 11,
            lineHeight = 17.sp,
        )
    }

    // 两栏：智能调节 + 当前策略
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val narrow = maxWidth < 720.dp
        val left: @Composable (Modifier) -> Unit = { m ->
            TechCard(modifier = m) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Txt("智能调节", color = p.text, size = 16, weight = FontWeight.SemiBold)
                            Spacer(Modifier.width(8.dp))
                            Pill(if (mode == "smart") "运行中" else "已暂停", color = if (mode == "smart") p.success else p.subText)
                        }
                        Spacer(Modifier.height(4.dp))
                        Txt("小模型（ONNX GRU + 在线微调）按负载类型 / 温度 / 供电自动选档", color = p.subText, size = 12)
                    }
                    Spacer(Modifier.width(12.dp))
                    SmartModeSwitch(checked = mode == "smart") { checked ->
                        onSend(buildJsonObject { put("cmd", "set_mode"); put("mode", if (checked) "smart" else "manual") })
                    }
                }
                Spacer(Modifier.height(16.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Txt("当前档位", color = p.subText, size = 12)
                        Spacer(Modifier.height(3.dp))
                        Txt(LEVEL_NAMES[curLevel] ?: "$curLevel 档", color = p.accent, size = 24, weight = FontWeight.SemiBold)
                    }
                    Column(horizontalAlignment = Alignment.End) {
                        Txt("决策来源", color = p.subText, size = 12)
                        Spacer(Modifier.height(4.dp))
                        Pill(sourceLabel(source), color = if (source.startsWith("model")) p.accent else p.subText)
                    }
                }
                Spacer(Modifier.height(14.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Pill("负载 ${loadName}", p.accent)
                    Pill("规则目标 ${LEVEL_NAMES[heuristic] ?: heuristic}", p.subText)
                    Pill(if (suggested != null) "模型建议 ${LEVEL_NAMES[suggested] ?: suggested}" else "模型建议 N/A", p.accent2)
                    if (!npuPresent) Pill("未检测到 NPU", p.warning)
                }
                if (model != null) {
                    Spacer(Modifier.height(14.dp))
                    val probs = model.arr("last_probs").mapNotNull { (it as? kotlinx.serialization.json.JsonPrimitive)?.content?.toDoubleOrNull() }
                    val topIdx = probs.indices.maxByOrNull { probs[it] }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        PulseDot(if (model.bool("ready")) p.success else p.warning, size = 4.dp)
                        Spacer(Modifier.width(8.dp))
                        Txt(
                            if (model.bool("ready")) {
                                "ONNX GRU 就绪 · ${model.str("device", "CPU · ONNX Runtime CPU EP · 1 线程")}" + (topIdx?.let { " · 最高概率 ${LEVEL_NAMES[it + 1] ?: ""} ${String.format(Locale.US, "%.0f%%", probs[it] * 100)}" } ?: "")
                            } else "模型未就绪（回退规则引擎）",
                            color = p.subText,
                            size = 12,
                        )
                    }
                    val reason = model.str("last_reason", "")
                    if (reason.isNotEmpty()) {
                        Spacer(Modifier.height(8.dp))
                        Txt("决策原因：$reason", color = p.subText, size = 12, lineHeight = 18.sp)
                    }
                }
                if (loadHint.isNotEmpty()) {
                    Spacer(Modifier.height(8.dp))
                    Txt("负载识别：$loadName · $loadHint", color = p.placeholder, size = 11, lineHeight = 16.sp)
                }
            }
        }
        val right: @Composable (Modifier) -> Unit = { m ->
            TechCard(modifier = m) {
                SectionHeader("当前生效策略", "只控处理器：当前电源方案直接限频/睿频/核心上限 + NPU 活跃进程效率模式；不切方案、不改亮度/息屏/睡眠")
                Spacer(Modifier.height(14.dp))
                val knobs = s.objOrNull("knobs")
                val capText = cpuCapText(knobs?.objOrNull("cpu_cap"))
                val isTargetCap = knobs?.objOrNull("target_cap") != null
                PolicyRow(
                    if (isTargetCap) "处理器限制（功耗目标）" else "处理器限制（档位）",
                    capText ?: "未限制 · 处理器原方案",
                    if (capText == null) p.subText else if (isTargetCap) p.warning else if (curLevel <= 2) p.accent2 else p.accent,
                )
                Spacer(Modifier.height(10.dp))
                PolicyRow("进程 EcoQoS", if (knobs?.bool("ecoqos") == true) "已对 NPU 活跃进程开启" else "未开启", if (knobs?.bool("ecoqos") == true) p.accent2 else p.subText)
                Spacer(Modifier.height(10.dp))
                PolicyRow("温度墙 / 性能下限", "${fmt(wall, 0)} °C / ${level?.int("perf_floor", 3) ?: 3} 档", p.subText)
                Spacer(Modifier.height(10.dp))
                PolicyRow("智能可调区间", "${level?.int("min", 1) ?: 1} ～ ${level?.int("max", 5) ?: 5} 档", p.subText)
                Spacer(Modifier.height(10.dp))
                val targetW = s.objOrNull("power_target")?.dbl("w", 0.0) ?: 0.0
                val targetExceeded = s.objOrNull("power_target")?.bool("exceeded", false) ?: false
                val targetEnforcing = s.objOrNull("power_target")?.bool("enforcing", false) ?: false
                val cpuCap = cpuCapText(s.objOrNull("power_target")?.objOrNull("cpu_cap"))
                PolicyRow(
                    "功耗目标（软件策略）",
                    if (targetW > 0.0) {
                        "${fmt(targetW, 2)} W" + when {
                            targetEnforcing && cpuCap != null -> " · 超限降档 + $cpuCap"
                            targetExceeded -> " · 当前超限已降档"
                            else -> " · 目标内"
                        }
                    } else "未启用",
                    if (targetW <= 0.0) p.subText else if (targetExceeded) p.danger else if (targetEnforcing) p.warning else p.success,
                )
                Spacer(Modifier.height(14.dp))
                Box(Modifier.fillMaxWidth().height(1.dp).background(p.cardBorder.copy(alpha = 0.7f)))
                Spacer(Modifier.height(12.dp))
                Txt(
                    "功耗拆分：核心 ${fmt(coresW, 2)} W · 核显/非核心 ${fmt(graphicsW, 2)} W · 内存 ${fmt(dramW, 2)} W",
                    color = p.subText,
                    size = 12,
                )
                Spacer(Modifier.height(4.dp))
                Txt("后端 ${s.str("backend", "-")} · 采样间隔 ${s.objOrNull("settings")?.int("sample_interval_ms", 3000)} ms", color = p.placeholder, size = 11)
            }
        }
        if (narrow) {
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                left(Modifier.fillMaxWidth())
                right(Modifier.fillMaxWidth())
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp), modifier = Modifier.fillMaxWidth()) {
                left(Modifier.weight(1.15f))
                right(Modifier.weight(1f))
            }
        }
    }

    // 历史曲线
    HistoryCard(s, history)

    // 底部小字：数据口径说明
    Txt(
        "数据口径：CPU 封装功耗 = Windows PDH Energy Meter 的 RAPL Package 域（MSR_PKG_ENERGY_STATUS，mW 原始分辨率，界面显示 2 位小数），与 LibreHardwareMonitor 的 CPU Package 同源；NPU 专属功耗 / 频率在 Windows 无公开读取接口，NPU 模型经 OpenVINO EP 运行。数据目录 $dataDir",
        color = p.placeholder,
        size = 11,
        lineHeight = 17.sp,
    )
}

@Composable
private fun VDivider() {
    Box(Modifier.width(1.dp).height(96.dp).background(LocalPalette.current.cardBorder.copy(alpha = 0.7f)))
}

@Composable
private fun PolicyRow(label: String, value: String, dotColor: Color) {
    val p = LocalPalette.current
    Row(verticalAlignment = Alignment.Top, modifier = Modifier.fillMaxWidth()) {
        Box(Modifier.padding(top = 5.dp).size(5.dp).clip(RoundedCornerShape(999.dp)).background(dotColor))
        Spacer(Modifier.width(9.dp))
        Txt(label, color = p.subText, size = 12)
        Spacer(Modifier.width(12.dp))
        Txt(
            value,
            color = p.text,
            size = 12,
            weight = FontWeight.Medium,
            modifier = Modifier.weight(1f),
            textAlign = TextAlign.End,
            maxLines = 2,
            lineHeight = 16.sp,
        )
    }
}

@Composable
private fun HistoryCard(s: JsonObject, history: List<HistoryPoint>) {
    val p = LocalPalette.current
    val grid = p.cardBorder.copy(alpha = 0.55f)
    val intervalMs = s.objOrNull("settings")?.int("sample_interval_ms", 3000) ?: 3000
    var hoverIdx by remember { mutableStateOf(-1) }
    val currentHistory by rememberUpdatedState(history)
    val fmtClock = remember { java.text.SimpleDateFormat("HH:mm:ss", Locale.US) }
    val activeIdx = hoverIdx.takeIf { it in history.indices }
    val activePoint = activeIdx?.let { history[it] }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader(
            title = "历史曲线",
            subtitle = "最近 ${history.size} 个采样点 · 采样间隔 ${intervalMs} ms · 累计周期 ${s.int("tick", 0)} · 鼠标悬停查看具体数值",
            trailing = {
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                    LegendDot(p.accent, "NPU 利用率 0–100%")
                    LegendDot(p.accent2, "CPU 封装功耗 0–40 W")
                    LegendDot(p.warning, "温度 30–90 °C")
                    LegendDot(p.subText, "档位 1–5")
                }
            },
        )
        Spacer(Modifier.height(14.dp))
        Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
            Column(
                modifier = Modifier.width(44.dp).height(180.dp),
                verticalArrangement = Arrangement.SpaceBetween,
                horizontalAlignment = Alignment.End,
            ) {
                listOf("40 W", "30 W", "20 W", "10 W", "0 W").forEach {
                    Txt(it, color = p.placeholder, size = 10, maxLines = 1)
                }
            }
            Spacer(Modifier.width(7.dp))
            BoxWithConstraints(modifier = Modifier.weight(1f).height(180.dp)) {
                val chartWidth = maxWidth
                Canvas(
                    modifier = Modifier.fillMaxSize().pointerInput(history.size) {
                        awaitPointerEventScope {
                            while (true) {
                                val event = awaitPointerEvent()
                                val count = currentHistory.size
                                when (event.type) {
                                    PointerEventType.Enter, PointerEventType.Move -> {
                                        val pos = event.changes.firstOrNull()?.position
                                        if (pos != null && count > 0) {
                                            val ratio = (pos.x / size.width.toFloat()).coerceIn(0f, 1f)
                                            hoverIdx = if (count <= 1) 0
                                            else (ratio * (count - 1)).toInt().coerceIn(0, count - 1)
                                        }
                                    }
                                    PointerEventType.Exit -> hoverIdx = -1
                                    else -> Unit
                                }
                            }
                        }
                    },
                ) {
                    val w = size.width
                    val h = size.height
                    for (i in 0..4) {
                        val y = h * i / 4f
                        drawLine(grid, Offset(0f, y), Offset(w, y), strokeWidth = 1f)
                    }
                    if (history.size < 2) return@Canvas
                    fun build(sel: (HistoryPoint) -> Float): Path {
                        val path = Path()
                        history.forEachIndexed { idx, pt ->
                            val x = w * idx / (history.size - 1).toFloat()
                            val y = h * (1f - sel(pt).coerceIn(0f, 1f))
                            if (idx == 0) path.moveTo(x, y) else path.lineTo(x, y)
                        }
                        return path
                    }
                    fun yOf(sel: (HistoryPoint) -> Float, pt: HistoryPoint): Float =
                        h * (1f - sel(pt).coerceIn(0f, 1f))

                    val npuSel: (HistoryPoint) -> Float = { (it.npuUtil / 100.0).toFloat() }
                    val pkgSel: (HistoryPoint) -> Float = { (it.packageW / 40.0).toFloat() }
                    val tempSel: (HistoryPoint) -> Float = { ((it.tempC - 30.0) / 60.0).toFloat() }
                    val lvlSel: (HistoryPoint) -> Float = { (((it.level - 1) / 4.0) * 0.92 + 0.04).toFloat() }

                    drawPath(build(npuSel), p.accent, style = Stroke(width = 2.2f, cap = StrokeCap.Round))
                    drawPath(build(pkgSel), p.accent2, style = Stroke(width = 2.2f, cap = StrokeCap.Round))
                    drawPath(build(tempSel), p.warning, style = Stroke(width = 2.2f, cap = StrokeCap.Round))
                    drawPath(
                        build(lvlSel),
                        p.subText,
                        style = Stroke(width = 1.5f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(7f, 6f))),
                    )
                    // 末端亮点
                    val last = history.last()
                    val lx = w
                    val ly = yOf(pkgSel, last)
                    drawCircle(p.accent2, radius = 3.5f, center = Offset(lx - 2f, ly))

                    // 悬停十字线与四个数据点
                    val idx = hoverIdx.takeIf { it in history.indices }
                    if (idx != null) {
                        val pt = history[idx]
                        val cx = w * idx / (history.size - 1).toFloat()
                        drawLine(p.text.copy(alpha = 0.38f), Offset(cx, 0f), Offset(cx, h), strokeWidth = 1.2f)
                        listOf(
                            p.accent to yOf(npuSel, pt),
                            p.accent2 to yOf(pkgSel, pt),
                            p.warning to yOf(tempSel, pt),
                            p.subText to yOf(lvlSel, pt),
                        ).forEach { (color, cy) ->
                            drawCircle(color, radius = 4.5f, center = Offset(cx, cy))
                            drawCircle(Color.Black.copy(alpha = 0.55f), radius = 1.8f, center = Offset(cx, cy))
                        }
                    }
                }
                if (history.size < 2) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Txt(
                            if (history.isEmpty()) "等待首个采样点…" else "已采集 1 个点，等待下一个采样周期…",
                            color = p.placeholder,
                            size = 12,
                        )
                    }
                }
                if (activeIdx != null && activePoint != null) {
                    val ratio = if (history.size <= 1) 0f else activeIdx / (history.size - 1).toFloat()
                    val pointX = chartWidth * ratio
                    val tipW = 204.dp
                    val rawX = if (ratio > 0.55f) pointX - tipW - 12.dp else pointX + 12.dp
                    val tipX = rawX.coerceIn(0.dp, (chartWidth - tipW).coerceAtLeast(0.dp))
                    Column(
                        modifier = Modifier
                            .width(tipW)
                            .offset(x = tipX, y = 8.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(p.surfaceHigh.copy(alpha = 0.96f))
                            .border(1.dp, p.accent.copy(alpha = 0.35f), RoundedCornerShape(10.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Txt(
                            "采样 #${activePoint.seq} · ${fmtClock.format(java.util.Date(activePoint.ts))}",
                            color = p.text,
                            size = 11,
                            weight = FontWeight.Medium,
                            maxLines = 1,
                        )
                        HistoryTipRow(p.accent, "NPU 利用率", String.format(Locale.US, "%.2f%%", activePoint.npuUtil))
                        HistoryTipRow(p.accent2, "CPU 封装功耗", String.format(Locale.US, "%.2f W", activePoint.packageW))
                        HistoryTipRow(p.warning, "温度", String.format(Locale.US, "%.1f °C", activePoint.tempC))
                        HistoryTipRow(p.success, "CPU 利用率（参考）", String.format(Locale.US, "%.1f%%", activePoint.cpuPct))
                        HistoryTipRow(p.subText, "档位", "L${activePoint.level}")
                    }
                }
            }
            Spacer(Modifier.width(7.dp))
            Column(
                modifier = Modifier.width(44.dp).height(180.dp),
                verticalArrangement = Arrangement.SpaceBetween,
                horizontalAlignment = Alignment.Start,
            ) {
                listOf("90 °C", "75 °C", "60 °C", "45 °C", "30 °C").forEach {
                    Txt(it, color = p.placeholder, size = 10, maxLines = 1)
                }
            }
        }
        Spacer(Modifier.height(4.dp))
        Row(modifier = Modifier.fillMaxWidth().padding(start = 51.dp, end = 51.dp), verticalAlignment = Alignment.CenterVertically) {
            if (history.isNotEmpty()) {
                Txt(fmtClock.format(java.util.Date(history.first().ts)), color = p.placeholder, size = 10)
            }
            Spacer(Modifier.weight(1f))
            Txt(
                if (history.size >= 2) "共 ${history.size} 个采样点 · 间隔 ${String.format(Locale.US, "%.1f", intervalMs / 1000.0)} 秒"
                else "等待曲线数据",
                color = p.placeholder,
                size = 10,
            )
            Spacer(Modifier.weight(1f))
            if (history.isNotEmpty()) {
                Txt(fmtClock.format(java.util.Date(history.last().ts)), color = p.placeholder, size = 10)
            }
        }
        Spacer(Modifier.height(6.dp))
        Txt(
            "左侧纵轴为 CPU 封装功耗（0–40 W），右侧纵轴为温度（30–90 °C）；NPU 利用率按 0–100% 映射，档位 1–5 虚线铺开。鼠标移到曲线上可查看该采样点的 NPU、功耗、温度、CPU 与档位具体数值。",
            color = p.placeholder,
            size = 11,
            lineHeight = 17.sp,
        )
    }
}

@Composable
private fun HistoryTipRow(color: Color, label: String, value: String) {
    val p = LocalPalette.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(6.dp).clip(RoundedCornerShape(999.dp)).background(color))
        Spacer(Modifier.width(6.dp))
        Txt(label, color = p.subText, size = 11)
        Spacer(Modifier.weight(1f))
        Txt(value, color = p.text, size = 11, weight = FontWeight.Medium, maxLines = 1)
    }
}

@Composable
private fun LegendDot(color: Color, label: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(7.dp).clip(RoundedCornerShape(999.dp)).background(color))
        Spacer(Modifier.width(5.dp))
        Txt(label, color = LocalPalette.current.subText, size = 11, maxLines = 1)
    }
}

// ============================================================================
// 功耗页
// ============================================================================

@Composable
private fun PowerPage(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val power = s.objOrNull("power")
    val level = s.objOrNull("level") ?: return
    val mode = s.str("mode", "smart")
    val thermal = s.objOrNull("thermal")
    val npu = s.objOrNull("npu")
    val procs = npu?.arr("processes") ?: emptyList()
    val packageW = power?.dblOrNull("package_w") ?: power?.dblOrNull("soc_w")
    val coresW = power?.dblOrNull("cores_w") ?: power?.dblOrNull("cpu_w")
    val graphicsW = power?.dblOrNull("graphics_w")
    val dramW = power?.dblOrNull("dram_w")
    val manual = level.int("manual", 3)
    val minB = level.int("min", 1)
    val maxB = level.int("max", 5)
    val perfFloor = level.int("perf_floor", 3)
    val wall = thermal?.dbl("temp_wall_c", 80.0) ?: 80.0

    PageHeader(
        eyebrow = "Power",
        title = "功耗与档位",
        subtitle = "Intel RAPL / Windows PDH Energy Meter：Package 是 CPU 封装总功耗（与 LibreHardwareMonitor 的 CPU Package 同源）；核心、核显、内存子域单独列出，避免把内存域误读成封装功耗。",
    )

    // 封装功耗大卡片 + 四域拆分
    TechCard(modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.Top) {
            ColorBadge("PKG", p.accent, 42.dp)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Txt("CPU 封装总功耗", color = p.subText, size = 13)
                    Spacer(Modifier.width(10.dp))
                    Pill("RAPL Package", p.accent)
                }
                Spacer(Modifier.height(8.dp))
                Row(verticalAlignment = Alignment.Bottom) {
                    Txt(fmt(packageW, 2), color = p.text, size = 46, weight = FontWeight.SemiBold)
                    Spacer(Modifier.width(8.dp))
                    Txt("W", color = p.subText, size = 16, modifier = Modifier.padding(bottom = 8.dp))
                    Spacer(Modifier.width(14.dp))
                    Txt("≈ 整颗 CPU 封装（核心 + 核显 + 内存控制器 + 非核心）", color = p.subText, size = 12, modifier = Modifier.padding(bottom = 9.dp))
                }
                Spacer(Modifier.height(6.dp))
                Txt(
                    "来源：PDH \\Energy Meter(*)\\Power 的 rapl_package0_pkg（mW → W），读数随 CPU 负载与档位波动（本机空闲数瓦到十余瓦、活跃可达约 27 W）；无需安装 PawnIO 内核驱动。",
                    color = p.subText,
                    size = 13,
                    lineHeight = 19.sp,
                )
            }
        }
        Spacer(Modifier.height(18.dp))
        PowerDomainRow("CPU 封装 Package", "pkg（MSR_PKG_ENERGY_STATUS）", packageW, 45.0, p.accent, "PKG")
        Spacer(Modifier.height(12.dp))
        PowerDomainRow("CPU 核心 PP0", "cores（MSR_PP0_ENERGY_STATUS）", coresW, 45.0, p.accent2, "P0")
        Spacer(Modifier.height(12.dp))
        PowerDomainRow("核显 / 非核心 PP1", "graphics（MSR_PP1_ENERGY_STATUS）", graphicsW, 45.0, p.warning, "P1")
        Spacer(Modifier.height(12.dp))
        PowerDomainRow("内存 DRAM", "dram（MSR_DRAM_ENERGY_STATUS）", dramW, 45.0, p.success, "DR")
    }

    // 精准功耗目标（数值 W）
    TechCard(modifier = Modifier.fillMaxWidth()) {
        val pt = s.objOrNull("power_target")
        val targetW = pt?.dbl("w", 0.0) ?: 0.0
        val exceeded = pt?.bool("exceeded", false) ?: false
        val enforcing = pt?.bool("enforcing", false) ?: false
        val cpuCap = cpuCapText(pt?.objOrNull("cpu_cap"))
        val overW = pt?.dbl("over_w", 0.0) ?: 0.0
        var customW by remember { mutableStateOf("") }
        val parsedW = customW.toDoubleOrNull()
        val validW = parsedW != null && parsedW >= 0.5 && parsedW <= 45.0
        SectionHeader(
            "精准功耗目标（W）",
            "按 RAPL 封装功耗实测值比对：超出目标 0.15 W 容差即自动降档并告警，支持 0.1 W 精度（如 5.0 W）；超限显著时启用分级处理器限制档（5 W 档：关睿频 + 最大状态 20% + 核心上限 25%，实测满载约 5.5 W）",
            trailing = {
                if (targetW > 0.0) Pill(if (enforcing && cpuCap != null) "限耗中 · $cpuCap" else "目标 ${fmt(targetW, 1)} W", if (exceeded) p.danger else if (enforcing) p.warning else p.success)
                else Pill("未启用", p.placeholder)
            },
        )
        Spacer(Modifier.height(10.dp))
        Txt(
            when {
                targetW <= 0.0 -> "当前未设置功耗目标 · 实测封装 ${fmt(packageW, 2)} W"
                exceeded && enforcing && cpuCap != null -> "当前 ${fmt(packageW, 2)} W 超过目标 ${fmt(targetW, 2)} W（超出 +${fmt(overW, 2)} W）· 已降档 + 处理器限制（$cpuCap，最小 5%）生效中；若 NPU 满载或平台底噪高于目标，界面会如实显示实测 W"
                exceeded -> "当前 ${fmt(packageW, 2)} W 超过目标 ${fmt(targetW, 2)} W（超出 +${fmt(overW, 2)} W）· 已降档并触发告警"
                enforcing && cpuCap != null -> "当前 ${fmt(packageW, 2)} W · 处理器限制（$cpuCap，最小 5%）生效中，待功耗回落到目标 85% 以下并连续 2 次采样后解除"
                else -> "当前 ${fmt(packageW, 2)} W ≤ 目标 ${fmt(targetW, 2)} W · 目标内"
            },
            color = if (exceeded) p.danger else if (enforcing) p.warning else p.text,
            size = 13,
            lineHeight = 19.sp,
        )
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("常用", color = p.subText, size = 12)
            for (w in listOf(5.0, 8.0, 15.0, 25.0)) {
                ChoiceChip("${fmt(w, 0)} W", selected = kotlin.math.abs(targetW - w) < 0.05) {
                    onSend(buildJsonObject { put("cmd", "set_power_target"); put("power_target_w", w) })
                }
            }
        }
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            BasicTextField(
                value = customW,
                onValueChange = { raw -> customW = raw.filter { it.isDigit() || it == '.' }.take(5) },
                singleLine = true,
                textStyle = TextStyle(color = p.text, fontSize = 13.sp),
                cursorBrush = SolidColor(p.accent),
                modifier = Modifier.width(112.dp),
                decorationBox = { inner ->
                    Box(
                        Modifier
                            .height(34.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(p.surfaceHigh)
                            .border(1.dp, if (validW || customW.isEmpty()) p.cardBorder else p.danger.copy(alpha = 0.7f), RoundedCornerShape(10.dp))
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        if (customW.isEmpty()) Txt("输入瓦数", color = p.placeholder, size = 12)
                        inner()
                    }
                },
            )
            Txt("W（0.5–45.0）", color = p.subText, size = 12)
            UiButton(
                text = "应用目标",
                onClick = { parsedW?.let { onSend(buildJsonObject { put("cmd", "set_power_target"); put("power_target_w", it) }) } },
                kind = UiButtonKind.Primary,
                enabled = validW,
                compact = true,
            )
            if (targetW > 0.0) {
                UiButton(
                    text = "关闭目标",
                    onClick = { onSend(buildJsonObject { put("cmd", "set_power_target"); put("power_target_w", 0.0) }) },
                    kind = UiButtonKind.Secondary,
                    compact = true,
                )
            }
            if (customW.isNotEmpty() && !validW) {
                Txt("请输入 0.5–45 之间的瓦数", color = p.danger, size = 12)
            }
        }
        Spacer(Modifier.height(8.dp))
        Txt(
            "说明：Intel NPU 驱动只暴露只读功率域（canControl=0，set 返回 unsupported），Windows 没有公开的 NPU 硬功耗上限接口，因此瓦数是软件策略目标而非硬件寄存器限幅。关键实测：系统默认激进睿频会让「最大处理器状态」失效；当前策略按目标选用处理器限制档——5 W 档关闭睿频、最大状态 20%、核心上限 25%（约 2/8 核），本机 4 核 CPU 满载实测约 5.5 W（两次压测 5.49–5.50 W）；约 10 W 档仅关闭睿频（约 10.4 W）；约 20 W 档限制睿频与最大状态 60%（约 24 W）。NPU 满载或平台底噪高于目标时仍可能超目标，界面如实显示实测 W，不伪造结果；目标关闭、解除或退出时自动恢复原电源方案的处理器设置。",
            color = p.subText,
            size = 12,
            lineHeight = 18.sp,
        )
    }

    // 手动档位与区间
    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader(
            "手动档位",
            "点击即切到手动模式并立即生效；手动选择同时作为个性化反馈样本进入在线微调",
            trailing = {
                if (mode == "manual") {
                    UiButton(
                        text = "切回智能模式",
                        onClick = { onSend(buildJsonObject { put("cmd", "set_mode"); put("mode", "smart") }) },
                        kind = UiButtonKind.Secondary,
                        compact = true,
                    )
                } else {
                    Pill("当前：智能模式", p.success)
                }
            },
        )
        Spacer(Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
            for (lv in 1..5) {
                val selected = mode == "manual" && manual == lv
                LevelButton(
                    level = lv,
                    label = LEVEL_SHORT[lv] ?: "$lv",
                    selected = selected,
                    modifier = Modifier.weight(1f),
                ) { onSend(buildJsonObject { put("cmd", "set_manual_level"); put("level", lv) }) }
            }
        }
        Spacer(Modifier.height(16.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(p.cardBorder.copy(alpha = 0.7f)))
        Spacer(Modifier.height(16.dp))
        PowerControls(s, level, onSend)
    }

    // NPU 活跃进程
    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("NPU 活跃进程", "来自 PDH GPU Engine 的 engtype_neural 或独立 NPU 适配器 engtype_compute 实例")
        Spacer(Modifier.height(14.dp))
        if (procs.isEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(26.dp).clip(RoundedCornerShape(999.dp)).border(1.dp, p.cardBorder, RoundedCornerShape(999.dp)), contentAlignment = Alignment.Center) {
                    Box(Modifier.size(5.dp).clip(RoundedCornerShape(999.dp)).background(p.accent.copy(alpha = 0.7f)))
                }
                Spacer(Modifier.width(12.dp))
                Column {
                    Txt("当前没有 NPU 活动实例", color = p.text, size = 13, weight = FontWeight.Medium)
                    Spacer(Modifier.height(3.dp))
                    Txt("NPU 空闲或当前没有进程调用 engtype_neural / NPU 适配器 engtype_compute 计数器（空闲时计数器不出现，并非异常）。", color = p.subText, size = 12)
                }
            }
        } else {
            for (proc in procs) {
                val o = proc as? JsonObject ?: continue
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                    Txt(o.str("name", "?"), color = p.text, size = 13, modifier = Modifier.weight(1f))
                    Txt("PID ${o.int("pid")}", color = p.placeholder, size = 11)
                    Spacer(Modifier.width(12.dp))
                    Txt("${fmt(o.dbl("util_pct"), 1)}%", color = p.accent, size = 13, weight = FontWeight.Medium)
                }
            }
        }
        val notes = s.arr("notes")
        if (notes.isNotEmpty()) {
            Spacer(Modifier.height(8.dp))
            notes.forEach { n ->
                Txt("· ${n.toString().trim('"')}", color = p.placeholder, size = 11, lineHeight = 17.sp)
            }
        }
    }
}

@Composable
private fun PowerDomainRow(label: String, sub: String, value: Double?, fullScale: Double, color: Color, badge: String) {
    val p = LocalPalette.current
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        ColorBadge(badge, color, 36.dp)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Txt(label, color = p.text, size = 14, weight = FontWeight.Medium)
                Spacer(Modifier.width(8.dp))
                Txt(sub, color = p.placeholder, size = 12, modifier = Modifier.weight(1f))
                Txt("${fmt(value, 2)} W", color = p.text, size = 14, weight = FontWeight.SemiBold)
            }
            Spacer(Modifier.height(7.dp))
            ProgressBar(fraction = ((value ?: 0.0) / fullScale).toFloat(), height = 6.dp, color = color)
        }
    }
}

@Composable
private fun LevelButton(level: Int, label: String, selected: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val p = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val shape = RoundedCornerShape(12.dp)
    val bg by animateColorAsState(
        when {
            selected -> p.accent
            hovered -> p.cardBorder.copy(alpha = 0.75f)
            else -> p.surfaceHover
        },
        tween(140),
        label = "levelBg",
    )
    val fg = if (selected) (if (p.dark) Color(0xFF08111F) else Color.White) else p.text
    Column(
        modifier = modifier
            .clip(shape)
            .background(bg)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .padding(vertical = 12.dp, horizontal = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Txt("$level", color = fg, size = 20, weight = FontWeight.SemiBold, maxLines = 1)
        Spacer(Modifier.height(2.dp))
        Txt(label, color = if (selected) fg.copy(alpha = 0.82f) else p.subText, size = 12, maxLines = 1)
    }
}

@Composable
private fun PowerControls(s: JsonObject, level: JsonObject, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val minB = level.int("min", 1)
    val maxB = level.int("max", 5)
    val perfFloor = level.int("perf_floor", 3)
    val wall = s.objOrNull("thermal")?.dbl("temp_wall_c", 80.0) ?: 80.0

    var dragBounds by remember { mutableStateOf<ClosedFloatingPointRange<Float>?>(null) }
    var dragWall by remember { mutableStateOf<Float?>(null) }
    var dragFloor by remember { mutableStateOf<Float?>(null) }
    val sliderColors = AccentSliderColors()

    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Txt("智能模式可调区间", color = p.text, size = 13, weight = FontWeight.Medium)
                Spacer(Modifier.height(3.dp))
                Txt("模型输出绝不会越界；当前 ${(dragBounds?.start ?: minB.toFloat()).toInt()} ～ ${(dragBounds?.endInclusive ?: maxB.toFloat()).toInt()} 档", color = p.subText, size = 12)
            }
            Pill("${(dragBounds?.start ?: minB.toFloat()).toInt()} – ${(dragBounds?.endInclusive ?: maxB.toFloat()).toInt()} 档", p.accent)
        }
        RangeSlider(
            value = dragBounds ?: (minB.toFloat()..maxB.toFloat()),
            onValueChange = { dragBounds = it },
            valueRange = 1f..5f,
            steps = 3,
            colors = sliderColors,
            onValueChangeFinished = {
                dragBounds?.let { r ->
                    val lo = r.start.toInt().coerceIn(1, 5)
                    val hi = r.endInclusive.toInt().coerceIn(1, 5)
                    if (lo <= hi) onSend(buildJsonObject { put("cmd", "set_bounds"); put("min", lo); put("max", hi) })
                }
                dragBounds = null
            },
        )
        Spacer(Modifier.height(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(20.dp), modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Txt("温度墙", color = p.text, size = 13, weight = FontWeight.Medium, modifier = Modifier.weight(1f))
                    Txt("${fmt((dragWall ?: wall.toFloat()).toDouble(), 0)} °C", color = p.accent, size = 13, weight = FontWeight.SemiBold)
                }
                Slider(
                    value = dragWall ?: wall.toFloat(),
                    onValueChange = { dragWall = it },
                    valueRange = 55f..100f,
                    steps = 8,
                    colors = sliderColors,
                    onValueChangeFinished = {
                        dragWall?.let { w -> onSend(buildJsonObject { put("cmd", "set_temp_wall"); put("temp_wall_c", w.toDouble()) }) }
                        dragWall = null
                    },
                )
                Txt("超过温度墙会降档，超出 5 °C 直接压到区间最低档", color = p.placeholder, size = 11)
            }
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Txt("性能下限", color = p.text, size = 13, weight = FontWeight.Medium, modifier = Modifier.weight(1f))
                    Txt("${(dragFloor ?: perfFloor.toFloat()).toInt()} 档", color = p.accent, size = 13, weight = FontWeight.SemiBold)
                }
                Slider(
                    value = dragFloor ?: perfFloor.toFloat(),
                    onValueChange = { dragFloor = it },
                    valueRange = 1f..5f,
                    steps = 3,
                    colors = sliderColors,
                    onValueChangeFinished = {
                        val f = (dragFloor ?: perfFloor.toFloat()).toInt().coerceIn(1, 5)
                        onSend(buildJsonObject { put("cmd", "set_perf_floor"); put("perf_floor", f) })
                        dragFloor = null
                    },
                )
                Txt("有负载时至少保持的档位，兼顾响应速度与性能下限", color = p.placeholder, size = 11)
            }
        }
    }
}

// ============================================================================
// 模型页
// ============================================================================

@Composable
private fun ModelPage(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val model = s.objOrNull("model")
    val sys = s.objOrNull("system")
    val load = s.objOrNull("load")
    PageHeader(
        eyebrow = "Model",
        title = "算法小模型",
        subtitle = "ONNX 小型 GRU 骨干（hidden=16，约 6.3 KB）+ Rust 输出层在线 SGD 微调；6 类专项负载识别；手动纠正是强标签立即学习，自动决策只作弱反馈。",
    )
    if (model == null) {
        TechCard(modifier = Modifier.fillMaxWidth()) {
            Txt("模型状态尚未生成（等待首个采样周期）", color = p.subText, size = 13)
        }
        return
    }
    val ready = model.bool("ready")
    val warmup = model.bool("warmup")
    val modelDevice = model.str("device", "CPU · ONNX Runtime CPU EP · 1 线程")

    TechCard(modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            ColorBadge("NN", p.accent, 42.dp)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Pill(if (ready) "ONNX Runtime 就绪" else "未就绪", if (ready) p.success else p.danger)
                    Pill(model.str("version", "?"), p.accent)
                    val modelDev = s.objOrNull("model")?.str("device", "CPU · ONNX Runtime CPU EP · 1 线程") ?: "CPU · ONNX Runtime CPU EP · 1 线程"
        Pill("执行设备：$modelDev", if (modelDev.contains("NPU")) p.success else p.accent2)
                    if (warmup) Pill("预热中 · 规则兜底", p.warning)
                    if (model.int("manual_boost_ticks", 0) > 0) {
                        Pill("手动强反馈定向学习中 · 剩 ${model.int("manual_boost_ticks", 0)} 周期", p.accent2)
                    }
                }
                Spacer(Modifier.height(10.dp))
                Txt(model.str("backbone", "ONNX GRU(16) + Rust 线性输出层在线微调"), color = p.text, size = 14, weight = FontWeight.Medium)
                model.str("error", "").takeIf { it.isNotEmpty() }?.let {
                    Spacer(Modifier.height(6.dp))
                    Txt("模型错误：$it", color = p.danger, size = 12)
                }
            }
            UiButton("重置在线模型", onClick = { onSend(buildJsonObject { put("cmd", "reset_model") }) }, kind = UiButtonKind.Secondary, compact = true)
        }
        Spacer(Modifier.height(16.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(p.cardBorder.copy(alpha = 0.7f)))
        Spacer(Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(30.dp)) {
            MiniStat("在线样本", "${model.int("samples", 0)}", p.accent)
            MiniStat("手动强样本", "${model.int("manual_samples", 0)}", p.success)
            MiniStat("自动弱样本", "${model.int("auto_samples", 0)}", p.subText)
            MiniStat("梯度更新（强 / 弱）", "${model.int("updates_manual", 0)} / ${model.int("updates_auto", 0)}", p.accent2)
            MiniStat("经验回放", "${model.int("replay_size", 0)}/64", p.success)
        }
        Spacer(Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(30.dp)) {
            val lossStart = model.dblOrNull("loss_start") ?: 0.0
            val lossNow = model.dblOrNull("loss_ema") ?: 0.0
            val lossDelta = model.dblOrNull("loss_delta") ?: 0.0
            MiniStat("Loss 起始 → 当前", "${fmt(lossStart, 3)} → ${fmt(lossNow, 3)}（${if (lossDelta <= 0) "" else "+"}${fmt(lossDelta, 3)}）", if (lossDelta <= 0) p.success else p.warning)
            MiniStat("参数漂移 ‖ΔW‖", fmt(model.dblOrNull("param_drift"), 4), p.warning)
            MiniStat("模型推理累计", "${model.int("infer_count", 0)} 次", p.accent)
            MiniStat("最近单次推理", "${fmt(model.dblOrNull("last_infer_us"), 0)} µs", p.accent)
            MiniStat("推理耗时（EMA）", "${fmt(model.dblOrNull("infer_us"), 0)} µs", p.warning)
            MiniStat("重置次数", "${model.int("reset_count", 0)}", p.subText)
        }
    }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("负载识别（专项场景）", "输入来自 NPU / CPU / GPU 3D / 视频编解码引擎利用率，6 类场景进入 GRU 特征并影响规则档位")
        Spacer(Modifier.height(14.dp))
        val curClass = load?.int("class", 0) ?: 0
        Row(verticalAlignment = Alignment.CenterVertically) {
            ColorBadge("LD", p.accent2, 38.dp)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Txt("当前负载：${load?.str("name", "—") ?: "—"}", color = p.accent, size = 16, weight = FontWeight.SemiBold)
                Spacer(Modifier.height(3.dp))
                Txt(load?.str("hint", "") ?: "", color = p.subText, size = 12, lineHeight = 18.sp)
            }
        }
        Spacer(Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
            load?.arr("classes")?.forEach { e ->
                val o = e as? JsonObject ?: return@forEach
                val on = o.int("class", -1) == curClass
                Pill(o.str("name", "?"), if (on) p.accent else p.placeholder)
            }
        }
        Spacer(Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(28.dp)) {
            MiniStat("NPU 利用率", "${fmt(s.objOrNull("npu")?.dblOrNull("util_pct"), 1)}%", p.accent)
            MiniStat("CPU 利用率", "${fmt(sys?.dblOrNull("cpu_pct"), 1)}%", p.accent2)
            MiniStat("GPU 3D 引擎", if (sys?.dblOrNull("gpu_3d_pct") == null) "N/A" else "${fmt(sys?.dblOrNull("gpu_3d_pct"), 1)}%", p.warning)
            MiniStat("视频编解码引擎", if (sys?.dblOrNull("video_codec_pct") == null) "N/A" else "${fmt(sys?.dblOrNull("video_codec_pct"), 1)}%", p.success)
        }
        if (modelDevice.contains("NPU")) {
            Spacer(Modifier.height(12.dp))
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.surfaceHigh).padding(horizontal = 14.dp, vertical = 12.dp)) {
                Txt(
                    "模型确实运行在 NPU（OpenVINO NPU 插件）：每次推理通常只需几十到几千微秒，而采样间隔约 3 秒，NPU 利用率是 PDH 统计的实时引擎占用平均值，所以空闲时四舍五入接近 0.00%。这里的 GPU 3D/Compute 读数与模型推理无关，本应用未安装 GPU 推理插件；界面里标为 NPU 的计数器识别的是 AI Boost 的无 3D 适配器 Compute 引擎（部分驱动也报 Neural）。",
                    color = p.subText,
                    size = 12,
                    lineHeight = 18.sp,
                )
            }
        }
    }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("输出层 5 档概率与决策原因", "离线预训练初值 + Rust 在线 SGD 微调；概率最高的一档进入候选，再受用户区间与温度墙硬约束")
        Spacer(Modifier.height(16.dp))
        val probs = model.arr("last_probs").mapNotNull { (it as? kotlinx.serialization.json.JsonPrimitive)?.content?.toDoubleOrNull() }
        if (probs.size == 5) {
            val top = probs.indices.maxByOrNull { probs[it] } ?: 0
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                probs.forEachIndexed { idx, prob ->
                    val isTop = idx == top
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Row(Modifier.width(92.dp), verticalAlignment = Alignment.CenterVertically) {
                            Box(Modifier.size(5.dp).clip(RoundedCornerShape(999.dp)).background(if (isTop) p.accent else p.placeholder.copy(alpha = 0.6f)))
                            Spacer(Modifier.width(7.dp))
                            Txt(LEVEL_NAMES[idx + 1] ?: "${idx + 1}", color = if (isTop) p.text else p.subText, size = 12, weight = if (isTop) FontWeight.SemiBold else FontWeight.Normal)
                        }
                        ProgressBar(
                            fraction = prob.toFloat().coerceIn(0f, 1f),
                            modifier = Modifier.weight(1f),
                            height = 6.dp,
                            color = if (isTop) p.accent else p.cardBorder.copy(alpha = 0.9f),
                        )
                        Spacer(Modifier.width(12.dp))
                        Txt(String.format(Locale.US, "%.3f", prob), color = if (isTop) p.accent else p.subText, size = 12, modifier = Modifier.width(48.dp), textAlign = TextAlign.End)
                    }
                }
            }
        } else {
            Txt("暂无概率输出（等待模型完成一次推理）", color = p.subText, size = 12)
        }
        Spacer(Modifier.height(16.dp))
        Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.surfaceHigh).padding(horizontal = 14.dp, vertical = 12.dp)) {
            Column {
                Txt("最近一次决策原因", color = p.subText, size = 11)
                Spacer(Modifier.height(5.dp))
                Txt(model.str("last_reason", "—").ifBlank { "—" }, color = p.text, size = 13, lineHeight = 20.sp)
            }
        }
        Spacer(Modifier.height(16.dp))
        Txt("说明：GRU 输出层学习的是「离线规则启发式 + 6 类负载识别」的选档策略，再用你的手动选择做在线个性化纠偏；模型权重会保存到本地，重置后回到预训练初值。", color = p.placeholder, size = 11, lineHeight = 17.sp)
    }

    val contributions = model.arr("last_contributions")
    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("输入特征与贡献（可解释性）", "贡献 = 最高概率档位相对其余档位平均的权重差 × 特征值；正值推动该档，负值拉低该档")
        Spacer(Modifier.height(14.dp))
        if (contributions.isEmpty()) {
            Txt("暂无贡献数据（等待模型完成一次推理）", color = p.subText, size = 12)
        } else {
            val rows = contributions.mapNotNull { it as? JsonObject }
            val maxAbs = rows.maxOfOrNull { kotlin.math.abs(it.dbl("contribution", 0.0)) }?.coerceAtLeast(1e-6) ?: 1.0
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                rows.forEach { o ->
                    val c = o.dbl("contribution", 0.0)
                    val color = if (c >= 0) p.accent2 else p.warning
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Txt(o.str("label", "?"), color = p.text, size = 12, modifier = Modifier.width(126.dp), maxLines = 1)
                        Txt(o.str("value", "—"), color = p.subText, size = 12, modifier = Modifier.width(86.dp), maxLines = 1)
                        ProgressBar(
                            fraction = (kotlin.math.abs(c) / maxAbs).toFloat().coerceIn(0f, 1f),
                            modifier = Modifier.weight(1f),
                            height = 5.dp,
                            color = color,
                        )
                        Spacer(Modifier.width(10.dp))
                        Txt(
                            (if (c >= 0) "+" else "") + String.format(Locale.US, "%.3f", c),
                            color = color,
                            size = 12,
                            weight = FontWeight.Medium,
                            modifier = Modifier.width(58.dp),
                            textAlign = TextAlign.End,
                        )
                        Spacer(Modifier.width(8.dp))
                        Txt("w ${String.format(Locale.US, "%+.2f", o.dbl("weight", 0.0))}", color = p.placeholder, size = 11, modifier = Modifier.width(62.dp), textAlign = TextAlign.End)
                    }
                }
            }
        }
    }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        val hist = model.arr("history").mapNotNull { it as? JsonObject }
        SectionHeader("决策历史（最近 ${hist.size} 次）", "时间 · 最终档位 · 来源 · 负载类型 · 概率最高档 / 原因")
        Spacer(Modifier.height(12.dp))
        if (hist.isEmpty()) {
            Txt("暂无决策历史（等待采样周期）", color = p.subText, size = 12)
        } else {
            val fmtTime = remember { java.text.SimpleDateFormat("HH:mm:ss", Locale.US) }
            hist.takeLast(12).reversed().forEachIndexed { idx, o ->
                if (idx > 0) RowDivider()
                val lvl = o.int("level", 3)
                val src = o.str("source", "")
                val manual = o.bool("manual")
                Column(Modifier.fillMaxWidth().padding(vertical = 9.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Txt(fmtTime.format(java.util.Date(o.dbl("ts_ms", 0.0).toLong())), color = p.placeholder, size = 11, modifier = Modifier.width(64.dp))
                        Txt(LEVEL_NAMES[lvl] ?: "$lvl 档", color = if (manual) p.accent2 else p.accent, size = 12, weight = FontWeight.SemiBold, modifier = Modifier.width(76.dp))
                        Txt(sourceLabel(src), color = p.text, size = 12, modifier = Modifier.width(128.dp), maxLines = 2)
                        Txt(o.str("load_name", "—"), color = p.subText, size = 11, maxLines = 1)
                        Spacer(Modifier.weight(1f))
                        val probs = o.arr("probs").mapNotNull { pr -> (pr as? kotlinx.serialization.json.JsonPrimitive)?.content?.toDoubleOrNull() }
                        val topIdx = probs.indices.maxByOrNull { probs[it] }
                        if (topIdx != null) {
                            Txt("P最高 ${(topIdx + 1)}档 ${String.format(Locale.US, "%.0f%%", probs[topIdx] * 100)}", color = p.subText, size = 11, maxLines = 1)
                        }
                    }
                    Spacer(Modifier.height(4.dp))
                    Txt(o.str("reason", ""), color = p.subText, size = 11, lineHeight = 16.sp, maxLines = 2)
                }
            }
        }
    }
}

@Composable
private fun MiniStat(label: String, value: String, color: Color) {
    val p = LocalPalette.current
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(4.dp).clip(RoundedCornerShape(999.dp)).background(color))
            Spacer(Modifier.width(6.dp))
            Txt(label, color = p.subText, size = 11)
        }
        Spacer(Modifier.height(5.dp))
        Txt(value, color = p.text, size = 16, weight = FontWeight.SemiBold, maxLines = 1)
    }
}

// ============================================================================
// 设置页
// ============================================================================

@Composable
private fun SettingsPage(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val st = s.objOrNull("settings") ?: return
    val backend = st.str("backend", "real")
    val theme = st.str("theme", "system")
    val interval = st.int("sample_interval_ms", 3000)

    PageHeader(
        eyebrow = "Settings",
        title = "设置与插件",
        subtitle = "配置与日志全部保存在本机 %APPDATA%\\NPUTune；主题支持跟随系统，偏好会立即写入 config.json。",
    )

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("运行与外观", "所有开关改动即时生效")
        Spacer(Modifier.height(12.dp))
        ToggleRow("开机自启", "写入当前用户启动项（HKCU\\...\\Run），登录后自动驻留托盘") {
            AccentSwitch(st.bool("autostart"), onSend, "autostart")
        }
        RowDivider()
        ToggleRow("关闭窗口时最小化到托盘", "关闭后继续在后台采样与调控，通过托盘图标退出") {
            AccentSwitch(st.bool("minimize_to_tray", true), onSend, "minimize_to_tray")
        }
        RowDivider()
        ToggleRow("写入采样日志", "JSONL 追加写入数据目录 logs/nputune.jsonl（含 package / cores / graphics / dram 字段）") {
            AccentSwitch(st.bool("log_samples", true), onSend, "log_samples")
        }
        RowDivider()
        SettingBlock("主题", "跟随系统时按 Windows 深浅色自动切换深色 / 浅色界面") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((key, label) in listOf("system" to "跟随系统", "light" to "浅色", "dark" to "深色")) {
                    ChoiceChip(label, selected = theme == key) {
                        onSend(buildJsonObject { put("cmd", "set_settings"); put("theme", key) })
                    }
                }
            }
        }
        RowDivider()
        val secLabel = if (interval % 1000 == 0) (interval / 1000).toString() else String.format(Locale.US, "%.1f", interval / 1000.0)
        var customSec by remember(interval) { mutableStateOf(secLabel) }
        SettingBlock("采样间隔（时间设置）", "默认 3 秒；间隔越长采样/推理/界面刷新越少、越省电。可选预设或自定义 0.5–300 秒") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((ms, label) in listOf(1000 to "1 秒", 2000 to "2 秒", 3000 to "3 秒", 5000 to "5 秒", 10000 to "10 秒", 30000 to "30 秒", 60000 to "60 秒")) {
                    ChoiceChip(label, selected = interval == ms) {
                        onSend(buildJsonObject { put("cmd", "set_settings"); put("sample_interval_ms", ms) })
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
            val customMs = ((customSec.toDoubleOrNull() ?: 0.0) * 1000.0).toLong()
            val valid = customMs in 500..300000
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                BasicTextField(
                    value = customSec,
                    onValueChange = { raw ->
                        customSec = raw.filter { it.isDigit() || it == '.' }.take(6)
                    },
                    singleLine = true,
                    textStyle = TextStyle(color = p.text, fontSize = 13.sp),
                    cursorBrush = SolidColor(p.accent),
                    modifier = Modifier.width(112.dp),
                    decorationBox = { inner ->
                        Box(
                            Modifier
                                .height(34.dp)
                                .clip(RoundedCornerShape(10.dp))
                                .background(p.surfaceHigh)
                                .border(1.dp, if (valid) p.cardBorder else p.danger.copy(alpha = 0.7f), RoundedCornerShape(10.dp))
                                .padding(horizontal = 12.dp),
                            contentAlignment = Alignment.CenterStart,
                        ) {
                            if (customSec.isEmpty()) Txt("自定义秒数", color = p.placeholder, size = 12)
                            inner()
                        }
                    },
                )
                Txt("秒（0.5–300）", color = p.subText, size = 12)
                UiButton(
                    text = "应用自定义",
                    onClick = {
                        onSend(buildJsonObject { put("cmd", "set_settings"); put("sample_interval_ms", customMs) })
                    },
                    kind = UiButtonKind.Primary,
                    enabled = valid,
                    compact = true,
                )
                if (!valid && customSec.isNotEmpty()) {
                    Txt("请输入 0.5–300 之间的秒数", color = p.danger, size = 12)
                }
            }
        }
    }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("数据后端", "real 读取真实 Windows 指标；mock 使用合成负载，便于无 NPU 机器演示")
        Spacer(Modifier.height(12.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            ChoiceChip("真实后端", selected = backend == "real") {
                onSend(buildJsonObject { put("cmd", "set_backend"); put("backend", "real") })
            }
            ChoiceChip("模拟后端", selected = backend == "mock") {
                onSend(buildJsonObject { put("cmd", "set_backend"); put("backend", "mock") })
            }
            Spacer(Modifier.weight(1f))
            Pill(if (backend == "mock") "当前：模拟数据" else "当前：真实数据", if (backend == "mock") p.warning else p.success)
        }
        if (backend == "mock") {
            Spacer(Modifier.height(14.dp))
            Txt("模拟场景", color = p.text, size = 13, weight = FontWeight.Medium)
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                for ((key, label) in listOf(
                    "idle" to "空闲", "office" to "轻办公", "light" to "轻载", "heavy" to "重载",
                    "burst" to "突发", "thermal" to "过热", "video" to "视频编解码",
                    "game" to "游戏/图形", "compile" to "编译/渲染"
                )) {
                    ChoiceChip(label, selected = st.str("mock_scenario") == key) {
                        onSend(buildJsonObject { put("cmd", "set_mock_scenario"); put("scenario", key) })
                    }
                }
            }
        }
    }

    PluginAndAlerts(s, onSend)

    Txt(
        "NPUTune 使用 MITNC-1.0 许可 · 核心版本 v${s.str("version", "?")} · 数据目录 %APPDATA%\\NPUTune（config.json / logs/nputune.jsonl）",
        color = p.placeholder,
        size = 11,
    )
}

@Composable
private fun SmartModeSwitch(checked: Boolean, onChange: (Boolean) -> Unit) {
    Switch(checked = checked, onCheckedChange = onChange, colors = AccentSwitchColors())
}

@Composable
private fun AccentSwitch(checked: Boolean, onSend: (JsonObject) -> Unit, key: String) {
    val sc = AccentSwitchColors()
    Switch(
        checked = checked,
        onCheckedChange = { v ->
            onSend(buildJsonObject { put("cmd", "set_settings"); put(key, v) })
        },
        colors = sc,
    )
}

@Composable
private fun ToggleRow(title: String, subtitle: String, trailing: @Composable () -> Unit) {
    val p = LocalPalette.current
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Column(Modifier.weight(1f)) {
            Txt(title, color = p.text, size = 14, weight = FontWeight.Medium)
            Spacer(Modifier.height(3.dp))
            Txt(subtitle, color = p.subText, size = 12, lineHeight = 17.sp)
        }
        Spacer(Modifier.width(16.dp))
        trailing()
    }
}

@Composable
private fun SettingBlock(title: String, subtitle: String, content: @Composable () -> Unit) {
    val p = LocalPalette.current
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Txt(title, color = p.text, size = 14, weight = FontWeight.Medium)
        Spacer(Modifier.height(3.dp))
        Txt(subtitle, color = p.subText, size = 12, lineHeight = 17.sp)
        Spacer(Modifier.height(10.dp))
        content()
    }
}

@Composable
private fun RowDivider() {
    val p = LocalPalette.current
    Column {
        Spacer(Modifier.height(12.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(p.cardBorder.copy(alpha = 0.7f)))
        Spacer(Modifier.height(12.dp))
    }
}

@Composable
private fun ChoiceChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val p = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val shape = RoundedCornerShape(10.dp)
    val bg by animateColorAsState(
        when {
            selected -> p.selectedBg
            hovered -> p.surfaceHover
            else -> p.surfaceHigh
        },
        tween(140),
        label = "choiceBg",
    )
    val border by animateColorAsState(if (selected) p.accent else Color.Transparent, tween(140), label = "choiceBorder")
    Box(
        modifier = Modifier
            .clip(shape)
            .background(bg)
            .border(1.dp, border, shape)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Txt(label, color = if (selected) p.accent else p.text, size = 13, weight = if (selected) FontWeight.Medium else FontWeight.Normal, maxLines = 1)
    }
}

@Composable
private fun PluginAndAlerts(s: JsonObject, onSend: (JsonObject) -> Unit) {
    val p = LocalPalette.current
    val plugins = s.arr("plugins")
    val warnings = s.arr("warnings")
    val alerts = s.arr("alerts")

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader("插件", "${plugins.size} 个已加载插件 · 通用插件框架，NPU 功耗面板为首个插件")
        Spacer(Modifier.height(14.dp))
        plugins.forEach { item ->
            val o = item as? JsonObject ?: return@forEach
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(p.surfaceHigh).padding(14.dp)
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Pill(o.str("id", "?"), p.accent)
                    Txt("${o.str("name", "")} v${o.str("version", "")}", color = p.text, size = 14, weight = FontWeight.SemiBold)
                    Spacer(Modifier.weight(1f))
                    Pill("运行中", p.success)
                }
                Spacer(Modifier.height(8.dp))
                Txt(o.str("description", ""), color = p.subText, size = 12, lineHeight = 18.sp)
                Spacer(Modifier.height(10.dp))
                Txt("能力", color = p.placeholder, size = 11, letterSpacing = 0.6f, weight = FontWeight.Medium)
                Spacer(Modifier.height(5.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                    o.arr("capabilities").forEach { cap ->
                        Pill(cap.toString().trim('"'), p.accent2)
                    }
                }
                Spacer(Modifier.height(10.dp))
                Txt("可控旋钮", color = p.placeholder, size = 11, letterSpacing = 0.6f, weight = FontWeight.Medium)
                Spacer(Modifier.height(5.dp))
                o.arr("knobs").forEach { k ->
                    Txt("· ${k.toString().trim('"')}", color = p.subText, size = 12, lineHeight = 18.sp)
                }
            }
        }
        warnings.forEach { w ->
            Spacer(Modifier.height(8.dp))
            Txt("提示：${w.toString().trim('"')}", color = p.warning, size = 12)
        }
    }

    TechCard(modifier = Modifier.fillMaxWidth()) {
        SectionHeader(
            title = "告警与事件",
            subtitle = if (alerts.isEmpty()) "暂无告警，系统运行正常" else "最近 ${minOf(alerts.size, 10)} 条（共 ${alerts.size} 条）",
            trailing = {
                UiButton(
                    text = "清空",
                    onClick = { onSend(buildJsonObject { put("cmd", "clear_alerts") }) },
                    kind = UiButtonKind.Secondary,
                    compact = true,
                    enabled = alerts.isNotEmpty(),
                )
            },
        )
        Spacer(Modifier.height(14.dp))
        if (alerts.isEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(26.dp).clip(RoundedCornerShape(999.dp)).border(1.dp, p.cardBorder, RoundedCornerShape(999.dp)), contentAlignment = Alignment.Center) {
                    Box(Modifier.size(5.dp).clip(RoundedCornerShape(999.dp)).background(p.success.copy(alpha = 0.8f)))
                }
                Spacer(Modifier.width(12.dp))
                Txt("运行正常：没有异常回退、模型缺失或写权限告警。", color = p.subText, size = 12)
            }
        } else {
            alerts.takeLast(10).reversed().forEachIndexed { idx, a ->
                val o = a as? JsonObject ?: return@forEachIndexed
                val sev = o.str("severity", "info")
                val color = when (sev) {
                    "error" -> p.danger
                    "warn" -> p.warning
                    else -> p.accent
                }
                if (idx > 0) RowDivider()
                Row(verticalAlignment = Alignment.Top) {
                    Box(Modifier.padding(top = 5.dp).size(6.dp).clip(RoundedCornerShape(999.dp)).background(color))
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Txt("[${o.str("source", "core")}] ${o.str("message", "")}", color = p.text, size = 13, lineHeight = 19.sp)
                    }
                }
            }
        }
    }
}

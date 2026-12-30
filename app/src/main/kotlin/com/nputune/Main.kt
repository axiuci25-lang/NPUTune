package com.nputune

import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowPosition
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import com.nputune.ui.NpuTuneApp
import java.awt.Color
import java.awt.Font
import java.awt.GraphicsEnvironment
import java.awt.MenuItem
import java.awt.MouseInfo
import java.awt.PopupMenu
import java.awt.RenderingHints
import java.awt.SystemTray
import java.awt.TrayIcon
import java.awt.event.MouseAdapter
import java.awt.event.MouseEvent
import java.awt.image.BufferedImage
import java.io.File

fun main() {
    val dataDir = System.getenv("APPDATA")?.let { File(it, "NPUTune") }
        ?: File(System.getProperty("user.home"), ".nputune")
    dataDir.mkdirs()
    val exePath = ProcessHandle.current().info().command().orElse("")

    // 启动 Rust 核心（JNI 同进程）：会立即采样一次并启动后台周期线程
    CoreClient.init(dataDir.absolutePath, exePath)
    Runtime.getRuntime().addShutdownHook(Thread { runCatching { CoreClient.shutdown() } })

    application {
        var visible by remember { mutableStateOf(true) }
        var hiddenNotified by remember { mutableStateOf(false) }
        val trayRef = remember { mutableStateOf<TrayIcon?>(null) }
        // 依据当前显示器可用区域（逻辑像素，已考虑缩放）自适应初始窗口大小，避免小屏/高缩放下窗口溢出
        val bounds = remember {
            runCatching { GraphicsEnvironment.getLocalGraphicsEnvironment().maximumWindowBounds }.getOrNull()
        }
        val winW = ((bounds?.width ?: 1160) - 16).coerceIn(720, 1160)
        val winH = ((bounds?.height ?: 710) - 16).coerceIn(460, 710)
        val windowState = rememberWindowState(
            width = winW.dp,
            height = winH.dp,
            position = WindowPosition(Alignment.Center),
        )

        fun quit() {
            CoreClient.shutdown()
            exitApplication()
        }

        LaunchedEffect(Unit) {
            if (SystemTray.isSupported()) {
                val tray = buildTrayIcon(
                    onShow = { visible = true },
                    onExit = { quit() },
                )
                runCatching { SystemTray.getSystemTray().add(tray) }
                trayRef.value = tray
            }
        }
        DisposableEffect(Unit) {
            onDispose {
                trayRef.value?.let { runCatching { SystemTray.getSystemTray().remove(it) } }
            }
        }

        Window(
            onCloseRequest = {
                val settings = CoreClient.snapshot().objOrNull("settings")
                val minimizeToTray = settings?.bool("minimize_to_tray", true) ?: true
                if (minimizeToTray && trayRef.value != null) {
                    visible = false
                    if (!hiddenNotified) {
                        trayRef.value?.displayMessage(
                            "NPUTune",
                            "已最小化到托盘，后台继续采样与智能调控；双击托盘图标恢复面板。",
                            TrayIcon.MessageType.INFO,
                        )
                        hiddenNotified = true
                    }
                } else {
                    quit()
                }
            },
            state = windowState,
            title = "NPUTune — NPU 功耗面板",
        ) {
            val awtWindow = window
            LaunchedEffect(visible) {
                awtWindow.isVisible = visible
                if (visible) {
                    awtWindow.toFront()
                    awtWindow.requestFocus()
                }
            }
            NpuTuneApp(exePath = exePath, dataDir = dataDir.absolutePath)
        }
    }
}

private fun makeTrayImage(): BufferedImage {
    val img = BufferedImage(32, 32, BufferedImage.TYPE_INT_ARGB)
    val g = img.createGraphics()
    g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
    g.color = Color(18, 72, 160)
    g.fillRoundRect(1, 1, 30, 30, 10, 10)
    g.color = Color(64, 170, 255)
    g.fillOval(19, 6, 8, 8)
    g.color = Color.WHITE
    g.font = Font("Segoe UI", Font.BOLD, 19)
    g.drawString("N", 8, 24)
    g.dispose()
    return img
}

private fun buildTrayIcon(onShow: () -> Unit, onExit: () -> Unit): TrayIcon {
    val popup = PopupMenu()
    val showItem = MenuItem("显示 NPUTune 面板")
    showItem.addActionListener { onShow() }
    popup.add(showItem)
    popup.addSeparator()
    val exitItem = MenuItem("退出（恢复电源模式）")
    exitItem.addActionListener { onExit() }
    popup.add(exitItem)
    val tray = TrayIcon(makeTrayImage(), "NPUTune NPU 功耗面板", popup)
    tray.isImageAutoSize = true
    tray.addMouseListener(object : MouseAdapter() {
        override fun mouseClicked(e: MouseEvent) {
            if (e.clickCount >= 2) onShow()
        }
    })
    return tray
}

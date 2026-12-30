//! 真实 Windows 后端（方案 A）：
//! - NPU 利用率 / 每进程占用：PDH `\GPU Engine(*)\Utilization Percentage` 中 engtype_neural
//! - 功耗：PDH `\Energy Meter(*)\Power`（Windows 自带 Intel RAPL 计数器，单位 mW）
//!   - `rapl_*_pkg`      → CPU Package（封装总功耗，主指标）
//!   - `rapl_*_pp0`      → CPU Cores（核心域）
//!   - `rapl_*_pp1`      → 核显/非核心域
//!   - `rapl_*_dram`     → CPU Memory（内存域）
//!   - `rapl_*_platform` → Platform（若机型提供）
//! - 温度：PDH `\Thermal Zone Information(*)\High Precision Temperature`（0.1K）
//! - CPU 利用率：GetSystemTimes
//! - 电源状态：GetSystemPowerStatus
//! - 可控旋钮：Windows 电源模式叠加层（PowerSetActiveOverlayScheme）+ NPU 活跃进程 EcoQoS
//!
//! 注意：Windows 没有公开接口读取 Intel NPU 专属功耗/频率/温度，也没有公开接口
//! 写入 NPU 功耗上限；这四个字段在真实后端里保持 None / 不写入。

use super::{Action, Backend, ProcessNpu, Sample};
use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::path::Path;

use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

// ---------------- PDH FFI ----------------
#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValueUnion {
    double_value: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValue {
    status: u32,
    value: PdhFmtCounterValueUnion,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValueItemW {
    name: *mut u16,
    value: PdhFmtCounterValue,
}

#[link(name = "pdh")]
extern "system" {
    fn PdhOpenQueryW(sz_data_source: *const u16, dw_user_data: usize, ph_query: *mut isize) -> u32;
    fn PdhAddEnglishCounterW(h_query: isize, sz_full_counter_path: *const u16, dw_user_data: usize, ph_counter: *mut isize) -> u32;
    fn PdhCollectQueryData(h_query: isize) -> u32;
    fn PdhGetFormattedCounterArrayW(
        h_counter: isize,
        dw_format: u32,
        lpdw_buffer_size: *mut u32,
        lpdw_item_count: *mut u32,
        item_buffer: *mut c_void,
    ) -> u32;
    fn PdhCloseQuery(h_query: isize) -> u32;
}

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct PdhQuery {
    query: isize,
    counters: Vec<(String, isize)>,
}

impl PdhQuery {
    fn new() -> Option<Self> {
        let mut q: isize = 0;
        let st = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut q) };
        if st != 0 {
            return None;
        }
        Some(Self { query: q, counters: Vec::new() })
    }

    fn add(&mut self, path: &str) -> usize {
        let mut c: isize = 0;
        let w = wide(path);
        let st = unsafe { PdhAddEnglishCounterW(self.query, w.as_ptr(), 0, &mut c) };
        if st == 0 {
            self.counters.push((path.to_string(), c));
        } else {
            self.counters.push((path.to_string(), 0));
        }
        self.counters.len() - 1
    }

    fn collect(&self) {
        if self.query != 0 {
            unsafe {
                PdhCollectQueryData(self.query);
            }
        }
    }

    /// 返回 (实例名, 数值) 列表；无数据时返回空
    fn array(&self, idx: usize, fmt: u32) -> Vec<(String, f64)> {
        let Some((_, counter)) = self.counters.get(idx) else {
            return Vec::new();
        };
        if *counter == 0 {
            return Vec::new();
        }
        let mut size: u32 = 0;
        let mut count: u32 = 0;
        let st = unsafe {
            PdhGetFormattedCounterArrayW(*counter, fmt, &mut size, &mut count, std::ptr::null_mut())
        };
        if st != PDH_MORE_DATA || size == 0 || count == 0 {
            return Vec::new();
        }
        let words = (size as usize).div_ceil(8);
        let mut buf: Vec<u64> = vec![0; words];
        let st2 = unsafe {
            PdhGetFormattedCounterArrayW(
                *counter,
                fmt,
                &mut size,
                &mut count,
                buf.as_mut_ptr() as *mut c_void,
            )
        };
        if st2 != 0 {
            return Vec::new();
        }
        let items = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr() as *const PdhFmtCounterValueItemW,
                count as usize,
            )
        };
        let mut out = Vec::with_capacity(items.len());
        for it in items {
            if it.value.status == 0 && !it.name.is_null() {
                // 读取以 0 结尾的宽字符串
                let mut len = 0usize;
                unsafe {
                    while *it.name.add(len) != 0 && len < 512 {
                        len += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.name, len));
                    out.push((name, it.value.value.double_value));
                }
            }
        }
        out
    }
}

impl Drop for PdhQuery {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

// ---------------- kernel32 / powrprof FFI ----------------
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}
impl FileTime {
    fn as_u64(&self) -> u64 {
        ((self.high as u64) << 32) | self.low as u64
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const GUID_BALANCED: Guid = Guid { data1: 0, data2: 0, data3: 0, data4: [0; 8] };
const GUID_BEST_POWER_EFFICIENCY: Guid = Guid {
    data1: 0x961c_c777,
    data2: 0x2547,
    data3: 0x4f9d,
    data4: [0x81, 0x74, 0x7d, 0x86, 0x18, 0x1b, 0x8a, 0x7a],
};
const GUID_BEST_PERFORMANCE: Guid = Guid {
    data1: 0xded5_74b5,
    data2: 0x45a0,
    data3: 0x4f42,
    data4: [0x87, 0x37, 0x46, 0x34, 0x5c, 0x09, 0xc2, 0x38],
};

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn SetProcessInformation(handle: isize, class: i32, info: *mut c_void, size: u32) -> i32;
    fn QueryFullProcessImageNameW(handle: isize, flags: u32, buf: *mut u16, size: *mut u32) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn LocalFree(mem: *mut c_void) -> *mut c_void;
}

#[link(name = "powrprof")]
extern "system" {
    fn PowerGetEffectiveOverlayScheme(out: *mut Guid) -> u32;
    fn PowerSetActiveOverlayScheme(scheme: *const Guid) -> u32;
    fn PowerSetActiveScheme(user_root: *mut c_void, scheme: *const Guid) -> u32;
    fn PowerGetActiveScheme(user_root: *mut c_void, scheme: *mut *mut Guid) -> u32;
    fn PowerDuplicateScheme(root_key: *mut c_void, src: *const Guid, dst: *mut *mut Guid) -> u32;
    fn PowerReadACValueIndex(
        root_key: *mut c_void,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        out: *mut u32,
    ) -> u32;
    fn PowerReadDCValueIndex(
        root_key: *mut c_void,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        out: *mut u32,
    ) -> u32;
    fn PowerWriteACValueIndex(
        root_key: *mut c_void,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        value: u32,
    ) -> u32;
    fn PowerWriteDCValueIndex(
        root_key: *mut c_void,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        value: u32,
    ) -> u32;
}

/// 平衡电源方案（唯一支持 Windows 电源模式叠加层的基础方案）
const SCHEME_BALANCED: Guid = Guid {
    data1: 0x381b_4222,
    data2: 0xf694,
    data3: 0x41f0,
    data4: [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e],
};

/// 显示子系统（SUB_VIDEO）与需要跨方案保留的显示设置：
/// 切到“平衡”承载叠加层时，Windows 会改用平衡方案自己的亮度/关屏超时，
/// 导致每次启动屏幕亮度被改写；这里在切换前把当前方案的显示设置复制过去。
const GUID_VIDEO_SUBGROUP: Guid = Guid {
    data1: 0x7516_b95f,
    data2: 0xf776,
    data3: 0x4464,
    data4: [0x8c, 0x53, 0x06, 0x16, 0x7f, 0x40, 0xcc, 0x99],
};
/// 显示器亮度（VIDEONORMALLEVEL，百分比）
const GUID_VIDEO_BRIGHTNESS: Guid = Guid {
    data1: 0xaded_5e82,
    data2: 0xb909,
    data3: 0x4619,
    data4: [0x99, 0x49, 0xf5, 0xd7, 0x1d, 0xac, 0x0b, 0xcb],
};
/// 在此时间后关闭显示（VIDEOIDLE，秒）
const GUID_VIDEO_IDLE: Guid = Guid {
    data1: 0x3c0b_c021,
    data2: 0xc8a8,
    data3: 0x4e07,
    data4: [0xa9, 0x73, 0x6b, 0x14, 0xcb, 0xcb, 0x2b, 0x7e],
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct DisplayPref {
    setting: Guid,
    ac: Option<u32>,
    dc: Option<u32>,
}

fn read_display_pref(scheme: &Guid, setting: &Guid) -> DisplayPref {
    let mut ac = 0u32;
    let mut dc = 0u32;
    let ac_ok = unsafe {
        PowerReadACValueIndex(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, setting, &mut ac) == 0
    };
    let dc_ok = unsafe {
        PowerReadDCValueIndex(std::ptr::null_mut(), scheme, &GUID_VIDEO_SUBGROUP, setting, &mut dc) == 0
    };
    DisplayPref {
        setting: *setting,
        ac: ac_ok.then_some(ac),
        dc: dc_ok.then_some(dc),
    }
}

fn read_display_prefs(scheme: &Guid) -> Vec<DisplayPref> {
    [GUID_VIDEO_BRIGHTNESS, GUID_VIDEO_IDLE]
        .iter()
        .map(|s| read_display_pref(scheme, s))
        .filter(|p| p.ac.is_some() || p.dc.is_some())
        .collect()
}

fn write_display_prefs(scheme: &Guid, prefs: &[DisplayPref]) {
    for pref in prefs {
        if let Some(ac) = pref.ac {
            unsafe {
                PowerWriteACValueIndex(
                    std::ptr::null_mut(),
                    scheme,
                    &GUID_VIDEO_SUBGROUP,
                    &pref.setting,
                    ac,
                );
            }
        }
        if let Some(dc) = pref.dc {
            unsafe {
                PowerWriteDCValueIndex(
                    std::ptr::null_mut(),
                    scheme,
                    &GUID_VIDEO_SUBGROUP,
                    &pref.setting,
                    dc,
                );
            }
        }
    }
}
/// “卓越性能”内置模板（系统切走后可能删除其副本，用于恢复时重建）
const GUID_ULTIMATE_TEMPLATE: Guid = Guid {
    data1: 0xe9a4_2b02,
    data2: 0xd5df,
    data3: 0x448d,
    data4: [0xaa, 0x00, 0x03, 0xf1, 0x47, 0x49, 0xeb, 0x61],
};

unsafe fn get_active_scheme() -> Option<Guid> {
    let mut p: *mut Guid = std::ptr::null_mut();
    if PowerGetActiveScheme(std::ptr::null_mut(), &mut p) == 0 && !p.is_null() {
        let g = *p;
        LocalFree(p as *mut c_void);
        Some(g)
    } else {
        None
    }
}

const PROCESS_SET_INFORMATION: u32 = 0x0200;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_POWER_THROTTLING_CLASS: i32 = 4;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

/// 只用于调试日志的可读标签（不参与任何控制逻辑）。
#[allow(dead_code)]
fn guid_name(g: &Guid) -> &'static str {
    const HIGH_PERF: Guid = Guid { data1: 0x8c5e_7fda, data2: 0xe8bf, data3: 0x4a96, data4: [0x9a, 0x85, 0xa6, 0xe2, 0x3a, 0x8c, 0x63, 0x5c] };
    const POWER_SAVER: Guid = Guid { data1: 0xa184_1308, data2: 0x3541, data3: 0x4fab, data4: [0xbc, 0x81, 0xf7, 0x15, 0x56, 0xf2, 0x0b, 0x4a] };
    const ULTIMATE_PERF: Guid = Guid { data1: 0x761e_bef3, data2: 0x3f24, data3: 0x4f26, data4: [0x90, 0x2d, 0xc2, 0x1c, 0x74, 0x86, 0x90, 0x2e] };
    if *g == GUID_BEST_POWER_EFFICIENCY {
        "best-power-efficiency"
    } else if *g == GUID_BEST_PERFORMANCE {
        "best-performance"
    } else if *g == SCHEME_BALANCED {
        "balanced"
    } else if *g == HIGH_PERF {
        "high-performance"
    } else if *g == POWER_SAVER {
        "power-saver"
    } else if *g == ULTIMATE_PERF {
        "ultimate-performance"
    } else {
        "custom/other"
    }
}

fn overlay_guid(name: &str) -> Guid {
    match name {
        "best-power-efficiency" => GUID_BEST_POWER_EFFICIENCY,
        "best-performance" => GUID_BEST_PERFORMANCE,
        _ => GUID_BALANCED,
    }
}

fn process_name(pid: u32) -> String {
    if pid == 0 {
        return "System".into();
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return format!("pid {}", pid);
        }
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(h);
        if ok == 0 {
            return format!("pid {}", pid);
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        Path::new(&full)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(full)
    }
}

/// 解析 GPU Engine 实例名：
/// pid_123_luid_0x00000000_0x0000b92a_phys_0_eng_0_engtype_neural
fn parse_engine_instance(name: &str) -> Option<(u32, String, String)> {
    let lower = name.to_ascii_lowercase();
    let engtype_pos = lower.find("_engtype_")?;
    let engtype = lower[engtype_pos + "_engtype_".len()..].to_string();
    let prefix = &lower[..engtype_pos];
    let pid_pos = prefix.find("pid_")?;
    let rest = &prefix[pid_pos + 4..];
    let pid_end = rest.find('_').unwrap_or(rest.len());
    let pid: u32 = rest[..pid_end].parse().ok()?;
    Some((pid, prefix.to_string(), engtype))
}

pub struct WindowsBackend {
    pdh: Option<PdhQuery>,
    idx_gpu: usize,
    idx_energy: usize,
    idx_thermal: usize,
    npu_present: bool,
    prev_cpu: Option<(u64, u64, u64)>, // idle, kernel, user
    applied_overlay: Option<String>,
    original_overlay: Option<Guid>,
    original_scheme: Option<Guid>,
    scheme_overridden: bool,
    /// 临时切到“平衡”前保存的平衡方案原始显示设置（亮度/关屏超时），restore 时写回
    saved_balanced_display: Option<Vec<DisplayPref>>,
    throttled: HashSet<u32>,
    last_active_pids: Vec<u32>,
    last_sample_ts: u64,
    notes: Vec<String>,
}

impl WindowsBackend {
    pub fn new() -> Self {
        let mut notes = Vec::new();
        let npu_present = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Class\{f01a9d53-3ff6-48d2-9f97-c8a7004be10c}")
            .is_ok();

        let mut pdh = PdhQuery::new();
        let (mut idx_gpu, mut idx_energy, mut idx_thermal) = (0usize, 0usize, 0usize);
        if let Some(q) = pdh.as_mut() {
            idx_gpu = q.add(r"\GPU Engine(*)\Utilization Percentage");
            idx_energy = q.add(r"\Energy Meter(*)\Power");
            idx_thermal = q.add(r"\Thermal Zone Information(*)\High Precision Temperature");
            // 预热一次，让速率型计数器有基线
            q.collect();
        } else {
            notes.push("PDH 初始化失败，真实后端无法采样".into());
        }

        let mut original_overlay = None;
        let original_scheme;
        unsafe {
            let mut g = GUID_BALANCED;
            if PowerGetEffectiveOverlayScheme(&mut g) == 0 {
                original_overlay = Some(g);
            }
            original_scheme = get_active_scheme();
        }

        Self {
            pdh,
            idx_gpu,
            idx_energy,
            idx_thermal,
            npu_present,
            prev_cpu: None,
            applied_overlay: None,
            original_overlay,
            original_scheme,
            scheme_overridden: false,
            saved_balanced_display: None,
            throttled: HashSet::new(),
            last_active_pids: Vec::new(),
            last_sample_ts: 0,
            notes,
        }
    }

    fn cpu_util(&mut self) -> f32 {
        unsafe {
            let (mut i, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default());
            if GetSystemTimes(&mut i, &mut k, &mut u) == 0 {
                return 0.0;
            }
            let cur = (i.as_u64(), k.as_u64(), u.as_u64());
            let Some(prev) = self.prev_cpu.replace(cur) else {
                return 0.0;
            };
            let idle = cur.0.saturating_sub(prev.0) as f64;
            let kernel = cur.1.saturating_sub(prev.1) as f64;
            let user = cur.2.saturating_sub(prev.2) as f64;
            let total = kernel + user;
            if total <= 0.0 {
                return 0.0;
            }
            (((total - idle) / total) * 100.0).clamp(0.0, 100.0) as f32
        }
    }

    fn set_ecoqos(&mut self, pid: u32, enable: bool) -> bool {
        if pid <= 4 || pid == unsafe { GetCurrentProcessId() } {
            return false;
        }
        unsafe {
            let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h == 0 {
                return false;
            }
            let mut st = PowerThrottlingState {
                version: 1,
                control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                state_mask: if enable { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
            };
            let ok = SetProcessInformation(
                h,
                PROCESS_POWER_THROTTLING_CLASS,
                &mut st as *mut PowerThrottlingState as *mut c_void,
                std::mem::size_of::<PowerThrottlingState>() as u32,
            ) != 0;
            CloseHandle(h);
            if ok {
                if enable {
                    self.throttled.insert(pid);
                } else {
                    self.throttled.remove(&pid);
                }
            }
            ok
        }
    }

    pub fn throttled_pids(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.throttled.iter().copied().collect();
        v.sort_unstable();
        v
    }
}

impl Backend for WindowsBackend {
    fn name(&self) -> String {
        "windows-real".into()
    }

    fn sample(&mut self) -> anyhow::Result<Sample> {
        let ts = super::now_ms();
        self.last_sample_ts = ts;
        self.notes.clear();

        let mut npu_util = 0.0f32;
        let mut npu_processes: Vec<ProcessNpu> = Vec::new();
        let mut package_w: Option<f32> = None;
        let mut cores_w: Option<f32> = None;
        let mut graphics_w: Option<f32> = None;
        let mut dram_w: Option<f32> = None;
        let mut temp_c: Option<f32> = None;

        if let Some(q) = self.pdh.as_ref() {
            q.collect();

            // --- NPU 利用率：所有 engtype_neural 引擎实例按 (luid+eng) 分组求和，再取最大 ---
            let gpu_fmt = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
            let rows = q.array(self.idx_gpu, gpu_fmt);
            let mut groups: BTreeMap<String, f32> = BTreeMap::new();
            let mut per_pid: BTreeMap<u32, BTreeMap<String, f32>> = BTreeMap::new();
            for (name, val) in rows {
                if val <= 0.0 {
                    continue;
                }
                if let Some((pid, engine_key, engtype)) = parse_engine_instance(&name) {
                    if engtype != "neural" {
                        continue;
                    }
                    let e = groups.entry(engine_key.clone()).or_insert(0.0);
                    *e += val as f32;
                    let pe = per_pid.entry(pid).or_default();
                    let e2 = pe.entry(engine_key).or_insert(0.0);
                    *e2 += val as f32;
                }
            }
            npu_util = groups.values().cloned().fold(0.0f32, f32::max).clamp(0.0, 100.0);
            for (pid, engines) in per_pid {
                let u = engines.values().cloned().fold(0.0f32, f32::max).clamp(0.0, 100.0);
                if u > 0.05 {
                    npu_processes.push(ProcessNpu { pid, name: process_name(pid), util_pct: round2(u) });
                }
            }
            npu_processes.sort_by(|a, b| b.util_pct.partial_cmp(&a.util_pct).unwrap_or(std::cmp::Ordering::Equal));
            npu_processes.truncate(8);
            self.last_active_pids = npu_processes.iter().map(|p| p.pid).collect();

            // --- RAPL 功耗（Energy Meter 单位 mW）---
            // 注意：所有实例名都以 `rapl_package0_` 为前缀（如 rapl_package0_pkg / _pp0 / _pp1 / _dram），
            // 不能按是否包含 "package" 分类，必须看具体域后缀，否则会把 DRAM 误当作封装功耗。
            let mut sums: [f64; 4] = [0.0; 4]; // package, cores(pp0), graphics(pp1), dram
            let mut present = [false; 4];
            for (name, val) in q.array(self.idx_energy, PDH_FMT_DOUBLE) {
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                if let Some(domain) = classify_rapl_domain(&name) {
                    sums[domain] += val;
                    present[domain] = true;
                }
            }
            // 多路封装时求和；单路（绝大多数笔记本/桌面）即该域读数。转换为 W 并四舍五入到 0.01 W。
            let take = |idx: usize, p: &[bool], s: &[f64]| -> Option<f32> {
                if p[idx] { Some(round2((s[idx] / 1000.0) as f32)) } else { None }
            };
            package_w = take(0, &present, &sums);
            cores_w = take(1, &present, &sums);
            graphics_w = take(2, &present, &sums);
            dram_w = take(3, &present, &sums);

            // --- 热区温度：High Precision Temperature 单位为 0.1K ---
            let trows = q.array(self.idx_thermal, PDH_FMT_DOUBLE);
            let mut max_t: Option<f32> = None;
            for (_name, val) in trows {
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                let c = (val / 10.0 - 273.15) as f32;
                if (10.0..=115.0).contains(&c) {
                    max_t = Some(max_t.map(|m| m.max(c)).unwrap_or(c));
                }
            }
            temp_c = max_t.map(round2);
        }

        let cpu_util = self.cpu_util();
        let mut on_ac = true;
        let mut battery_pct = None;
        unsafe {
            let mut st = SystemPowerStatus::default();
            if GetSystemPowerStatus(&mut st) != 0 {
                on_ac = st.ac_line_status == 1 || st.battery_flag == 128;
                if st.battery_life_percent <= 100 {
                    battery_pct = Some(st.battery_life_percent as f32);
                }
            }
        }

        let mut notes = self.notes.clone();
        if !self.npu_present {
            notes.push("未检测到 ComputeAccelerator 类 NPU 设备".into());
        }
        if npu_util == 0.0 && self.npu_present {
            notes.push("当前没有 engtype_neural 活动实例（空闲时 NPU 计数器不出现）".into());
        }
        if temp_c.is_some() {
            notes.push("温度为 Windows 热区计数器读数，并非 NPU 专用温度".into());
        }
        if self.scheme_overridden {
            notes.push("为使功耗档位生效，已临时把基础电源方案切到“平衡”承载叠加层（沿用当前屏幕亮度/关屏时间，不改变显示设置）；退出后自动恢复原方案".into());
        }

        Ok(Sample {
            ts_ms: ts,
            backend: "windows-real".into(),
            npu_present: self.npu_present,
            npu_util_pct: round2(npu_util),
            npu_power_w: None,
            npu_freq_mhz: None,
            package_power_w: package_w,
            cores_power_w: cores_w,
            graphics_power_w: graphics_w,
            dram_power_w: dram_w,
            temp_c,
            cpu_util_pct: round2(cpu_util),
            on_ac,
            battery_pct,
            npu_processes,
            notes,
        })
    }

    fn apply(&mut self, action: &Action) -> anyhow::Result<()> {
        let mut errs: Vec<String> = Vec::new();

        // 旋钮 1：Windows 电源模式叠加层（节能 / 平衡 / 性能）
        // 叠加层只在“平衡”基础方案下生效：若当前是卓越性能/高性能/节能，临时切到平衡承载叠加层，restore() 切回原方案
        let guid = overlay_guid(&action.overlay);
        let mut scheme_ok = true;
        let current_scheme = unsafe { get_active_scheme() };
        match current_scheme {
            Some(cur) if cur != SCHEME_BALANCED => {
                // 切换基础方案会连带使用目标方案自己的显示器亮度与关屏超时：
                // 先把用户当前方案的显示设置复制到“平衡”方案，并暂存平衡方案原值，退出时写回。
                let user_display = read_display_prefs(&cur);
                let balanced_display = read_display_prefs(&SCHEME_BALANCED);
                if !user_display.is_empty() {
                    write_display_prefs(&SCHEME_BALANCED, &user_display);
                }
                let st = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &SCHEME_BALANCED) };
                if st == 0 {
                    self.scheme_overridden = true;
                    self.saved_balanced_display = Some(balanced_display);
                } else {
                    // 切换失败：把刚改写的平衡方案显示设置恢复原样
                    if !balanced_display.is_empty() {
                        write_display_prefs(&SCHEME_BALANCED, &balanced_display);
                    }
                    scheme_ok = false;
                    errs.push(format!("切换到平衡基础电源方案失败 (status=0x{st:08X})"));
                }
            }
            Some(_) => {}
            None => {
                scheme_ok = false;
                errs.push("读取当前电源方案失败".into());
            }
        }
        if scheme_ok {
            let st = unsafe { PowerSetActiveOverlayScheme(&guid) };
            if st == 0 {
                self.applied_overlay = Some(action.overlay.clone());
            } else {
                errs.push(format!("设置 Windows 电源模式叠加层失败 (status=0x{st:08X})"));
            }
        }

        // 旋钮 2：对 NPU 活跃进程施加/解除 EcoQoS 效率模式
        let active_pids: Vec<u32> = self.last_active_pids.clone();
        if action.ecoqos {
            for pid in active_pids {
                if !self.throttled.contains(&pid) {
                    let _ = self.set_ecoqos(pid, true);
                }
            }
        } else {
            let pids: Vec<u32> = self.throttled.iter().copied().collect();
            for pid in pids {
                let _ = self.set_ecoqos(pid, false);
            }
        }

        if errs.is_empty() {
            Ok(())
        } else {
            Err(anyhow::anyhow!(errs.join("; ")))
        }
    }

    fn restore(&mut self) {
        // 1) 先恢复原始叠加层（此时可能正处于“平衡”基础方案）
        if let Some(orig) = self.original_overlay {
            unsafe {
                PowerSetActiveOverlayScheme(&orig);
            }
        } else if self.applied_overlay.is_some() {
            let g = GUID_BALANCED;
            unsafe {
                PowerSetActiveOverlayScheme(&g);
            }
        }
        self.applied_overlay = None;

        // 2) 若曾临时切到平衡方案，恢复用户原来的基础电源方案
        if self.scheme_overridden {
            if let Some(orig) = self.original_scheme {
                if orig != SCHEME_BALANCED {
                    let mut st = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &orig) };
                    if st != 0 {
                        // 原方案可能已被系统移除（例如“卓越性能”的内置模板副本）：尝试重建并激活
                        let mut newp: *mut Guid = std::ptr::null_mut();
                        let mut rc = unsafe { PowerDuplicateScheme(std::ptr::null_mut(), &orig, &mut newp) };
                        if rc != 0 || newp.is_null() {
                            newp = std::ptr::null_mut();
                            rc = unsafe {
                                PowerDuplicateScheme(std::ptr::null_mut(), &GUID_ULTIMATE_TEMPLATE, &mut newp)
                            };
                        }
                        if rc == 0 && !newp.is_null() {
                            let g = unsafe { *newp };
                            unsafe { LocalFree(newp as *mut c_void) };
                            st = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &g) };
                        }
                        if st != 0 {
                            // 最后兜底：至少回到平衡方案
                            unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &SCHEME_BALANCED) };
                        }
                    }
                }
            }
            self.scheme_overridden = false;
        }

        // 3) 已切回原方案后，把“平衡”方案自己的显示设置（亮度/关屏超时）写回原值；
        //    此时平衡方案非活动方案，写回不会造成屏幕亮度跳变。
        if let Some(saved) = self.saved_balanced_display.take() {
            if !saved.is_empty() {
                write_display_prefs(&SCHEME_BALANCED, &saved);
            }
        }

        let pids: Vec<u32> = self.throttled.iter().copied().collect();
        for pid in pids {
            let _ = self.set_ecoqos(pid, false);
        }
        self.throttled.clear();
    }
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        self.restore();
    }
}

/// 将 Windows Energy Meter 的 RAPL 实例名归类到具体功耗域。
/// 返回：0=CPU Package（封装总功耗） 1=CPU Cores（PP0） 2=Graphics/非核心（PP1） 3=DRAM/Memory。
///
/// 实测实例名形如 `rapl_package0_pkg` / `rapl_package0_pp0` / `rapl_package0_pp1` / `rapl_package0_dram`，
/// **每个实例都带 `package` 前缀**，因此必须先按后缀区分具体域，再判断 Package。
fn classify_rapl_domain(name: &str) -> Option<usize> {
    let l = name.trim().to_ascii_lowercase();
    if l.is_empty() || l == "_total" || l.ends_with("_total") || l.starts_with("total") {
        return None;
    }
    if l.contains("pp0") || l.ends_with("_cores") || l.ends_with("cores") {
        return Some(1);
    }
    if l.contains("pp1") || l.contains("_gt") || l.ends_with("graphics") || l.ends_with("_uncore") {
        return Some(2);
    }
    if l.contains("dram") || l.contains("_mem") || l.ends_with("memory") {
        return Some(3);
    }
    if l.contains("platform") || l.contains("psys") {
        return None; // 平台/PSYS 域不等于封装，忽略，避免混入 Package
    }
    if l.contains("pkg") || l.contains("package") || l.ends_with("_soc") || l.contains("_soc_") {
        return Some(0);
    }
    None
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod rapl_tests {
    use super::classify_rapl_domain;

    #[test]
    fn rapl_instances_are_classified_by_domain_not_by_common_prefix() {
        // 真实机器上的四个实例名
        assert_eq!(classify_rapl_domain("rapl_package0_pkg"), Some(0));
        assert_eq!(classify_rapl_domain("rapl_package0_pp0"), Some(1));
        assert_eq!(classify_rapl_domain("rapl_package0_pp1"), Some(2));
        assert_eq!(classify_rapl_domain("rapl_package0_dram"), Some(3));
        // DRAM 绝不能被当作封装功耗（旧 bug：0.1 W 被显示成 SoC 封装功耗）
        assert_ne!(classify_rapl_domain("rapl_package0_dram"), Some(0));
        // 汇总项与平台域忽略
        assert_eq!(classify_rapl_domain("_total"), None);
        assert_eq!(classify_rapl_domain("rapl_package0_platform"), None);
        // 大小写与空格容错
        assert_eq!(classify_rapl_domain(" RAPL_Package1_PKG "), Some(0));
        assert_eq!(classify_rapl_domain("RAPL_DRAM"), Some(3));
        // 多封装序号不影响分类
        assert_eq!(classify_rapl_domain("rapl_package1_pp0"), Some(1));
        assert_eq!(classify_rapl_domain("rapl_package1_dram"), Some(3));
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    #[ignore = "真机冒烟：读写 Windows 电源叠加层并恢复"]
    fn real_backend_smoke() {
        let mut b = WindowsBackend::new();
        let s1 = b.sample().expect("sample1");
        std::thread::sleep(Duration::from_millis(900));
        let s2 = b.sample().expect("sample2");
        println!("SAMPLE1 {}", serde_json::to_string(&s1).unwrap());
        println!("SAMPLE2 {}", serde_json::to_string(&s2).unwrap());
        println!("throttled before {:?}", b.throttled_pids());
        assert!(s2.npu_present, "应检测到 NPU 设备");
        let pkg = s2.package_power_w.expect("RAPL Package（CPU 封装）功耗应有读数");
        let cores = s2.cores_power_w.expect("RAPL PP0（CPU 核心）功耗应有读数");
        println!("POWER package={pkg:.2}W cores={cores:.2}W graphics={:?} dram={:?}", s2.graphics_power_w, s2.dram_power_w);
        assert!(pkg > 1.0, "CPU 封装功耗应大于 1W（空载也应有数瓦），实际 {pkg}");
        assert!(cores <= pkg + 1.0, "核心功耗不应明显超过封装总功耗: cores={cores} pkg={pkg}");

        let orig = b.original_overlay.expect("应能读取原始 overlay");
        let orig_scheme = b.original_scheme.expect("应能读取原始电源方案");
        println!("ORIG overlay {:?} ({}) scheme {:?} ({})", orig, guid_name(&orig), orig_scheme, guid_name(&orig_scheme));
        let orig_bright = read_display_pref(&orig_scheme, &GUID_VIDEO_BRIGHTNESS);
        let orig_idle = read_display_pref(&orig_scheme, &GUID_VIDEO_IDLE);
        let balanced_before = read_display_prefs(&SCHEME_BALANCED);
        println!("ORIG display {:?} {:?}", orig_bright, orig_idle);

        let a1 = Action::from_level(1);
        b.apply(&a1).expect("apply level1");
        let mut cur = GUID_BALANCED;
        unsafe { PowerGetEffectiveOverlayScheme(&mut cur) };
        let cur_scheme = unsafe { get_active_scheme() }.unwrap();
        println!("AFTER apply(1) scheme {} overlay {:?} ({})", guid_name(&cur_scheme), cur, guid_name(&cur));
        assert_eq!(cur_scheme, SCHEME_BALANCED, "叠加层需要平衡基础方案承载");
        assert_eq!(cur, GUID_BEST_POWER_EFFICIENCY);
        let active_bright = read_display_pref(&cur_scheme, &GUID_VIDEO_BRIGHTNESS);
        let active_idle = read_display_pref(&cur_scheme, &GUID_VIDEO_IDLE);
        println!("AFTER apply(1) active display {:?} {:?}", active_bright, active_idle);
        assert_eq!(active_bright.ac, orig_bright.ac, "切换基础方案后屏幕亮度（AC）不得变化");
        assert_eq!(active_bright.dc, orig_bright.dc, "切换基础方案后屏幕亮度（DC）不得变化");
        assert_eq!(active_idle.ac, orig_idle.ac, "切换基础方案后关屏超时（AC）不得变化");
        assert_eq!(active_idle.dc, orig_idle.dc, "切换基础方案后关屏超时（DC）不得变化");

        let a5 = Action::from_level(5);
        b.apply(&a5).expect("apply level5");
        let mut cur5 = GUID_BALANCED;
        unsafe { PowerGetEffectiveOverlayScheme(&mut cur5) };
        println!("AFTER apply(5) overlay {:?} ({})", cur5, guid_name(&cur5));
        assert_eq!(cur5, GUID_BEST_PERFORMANCE);

        b.restore();
        let mut after = GUID_BALANCED;
        unsafe { PowerGetEffectiveOverlayScheme(&mut after) };
        let after_scheme = unsafe { get_active_scheme() }.unwrap();
        println!(
            "AFTER restore scheme {:?} ({}) overlay {:?} ({})",
            after_scheme, guid_name(&after_scheme), after, guid_name(&after)
        );
        assert_eq!(after_scheme, orig_scheme, "restore 后必须回到原始基础电源方案");
        assert_eq!(after, orig, "restore 后必须回到原始 overlay");
        assert_eq!(
            read_display_pref(&after_scheme, &GUID_VIDEO_BRIGHTNESS).ac,
            orig_bright.ac,
            "restore 后原方案屏幕亮度不得变化"
        );
        assert_eq!(
            read_display_prefs(&SCHEME_BALANCED),
            balanced_before,
            "restore 后必须把平衡方案的原始显示设置写回"
        );
    }
}

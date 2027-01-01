//! 真实 Windows 后端（方案 A）：
//! - NPU 利用率 / 每进程占用：PDH `\GPU Engine(*)\Utilization Percentage` 中 engtype_neural，
//!   或非 GPU 适配器上的 engtype_compute（Core Ultra 256V 的 AI Boost 以 compute 暴露）
//! - 功耗：PDH `\Energy Meter(*)\Power`（Windows 自带 Intel RAPL 计数器，单位 mW）
//!   - `rapl_*_pkg`      → CPU Package（封装总功耗，主指标）
//!   - `rapl_*_pp0`      → CPU Cores（核心域）
//!   - `rapl_*_pp1`      → 核显/非核心域
//!   - `rapl_*_dram`     → CPU Memory（内存域）
//!   - `rapl_*_platform` → Platform（若机型提供）
//! - 温度：PDH `\Thermal Zone Information(*)\High Precision Temperature`（0.1K）
//! - CPU 利用率：GetSystemTimes
//! - 电源状态：GetSystemPowerStatus
//! - 可控旋钮：当前活动电源方案的处理器子组（最小/最大处理器状态、核心数上限、睿频模式）+ NPU 活跃进程 EcoQoS。
//!   只在当前电源方案内写上述 5 项处理器设置并回读校验；不切换电源方案、不设置叠加层、不改亮度/息屏/睡眠等任何其它设置。
//!
//! 注意：Windows 没有公开接口读取 Intel NPU 专属功耗/频率/温度，也没有公开接口
//! 写入 NPU 功耗上限；这四个字段在真实后端里保持 None / 不写入。

use super::{Action, Backend, CpuCapProfile, ProcessNpu, Sample};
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
    fn PowerSetActiveScheme(user_root: *mut c_void, scheme: *const Guid) -> u32;
    fn PowerGetActiveScheme(user_root: *mut c_void, scheme: *mut *mut Guid) -> u32;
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

/// 内置「平衡」电源方案（仅用于日志可读标签，不参与任何控制写入）
const SCHEME_BALANCED: Guid = Guid {
    data1: 0x381b_4222,
    data2: 0xf694,
    data3: 0x41f0,
    data4: [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e],
};

/// 处理器子系统（SUB_PROCESSOR）
const GUID_PROCESSOR_SUBGROUP: Guid = Guid {
    data1: 0x5453_3251, data2: 0x82be, data3: 0x4824,
    data4: [0x96, 0xc1, 0x47, 0xb6, 0x0b, 0x74, 0x0d, 0x00],
};
/// 最小处理器状态（PROCTHROTTLEMIN，%）
const GUID_PROCTHROTTLEMIN: Guid = Guid {
    data1: 0x893d_ee8e, data2: 0x2bef, data3: 0x41e0,
    data4: [0x89, 0xc6, 0xb5, 0x5d, 0x09, 0x29, 0x96, 0x4c],
};
/// 最大处理器状态（PROCTHROTTLEMAX，%）
const GUID_PROCTHROTTLEMAX: Guid = Guid {
    data1: 0xbc50_38f7, data2: 0x23e0, data3: 0x4960,
    data4: [0x96, 0xda, 0x33, 0xab, 0xaf, 0x59, 0x35, 0xec],
};
/// 最小/最大处理器核心数（CPMINCORES / CPMAXCORES，%）：限制参与调度的核心占比，实测 25% + 关睿频可把满载压到约 5.3 W
const GUID_CPMINCORES: Guid = Guid {
    data1: 0x0cc5_b647, data2: 0xc1df, data3: 0x4637,
    data4: [0x89, 0x1a, 0xde, 0xc3, 0x5c, 0x31, 0x85, 0x83],
};
const GUID_CPMAXCORES: Guid = Guid {
    data1: 0xea06_2031, data2: 0x0e34, data3: 0x4ff1,
    data4: [0x9b, 0x6d, 0xeb, 0x10, 0x59, 0x33, 0x40, 0x28],
};
/// 处理器性能提升模式（PERFBOOSTMODE）：0=关闭（实测让 PROCTHROTTLEMAX 真正生效），1=启用，2=激进（系统卓越性能默认）
const GUID_PERFBOOSTMODE: Guid = Guid {
    data1: 0xbe33_7238, data2: 0x0d82, data3: 0x4146,
    data4: [0xa9, 0x60, 0x4f, 0x37, 0x49, 0xd4, 0x70, 0xc7],
};
/// 以下显示/睡眠等 GUID 与只读枚举仅用于真机回归断言：
/// 验证 NPUTune 写入处理器限制档前后，亮度/息屏/睡眠以及其它所有子设置逐项保持不变。
#[cfg(test)]
const GUID_VIDEO_SUBGROUP: Guid = Guid {
    data1: 0x7516_b95f,
    data2: 0xf776,
    data3: 0x4464,
    data4: [0x8c, 0x53, 0x06, 0x16, 0x7f, 0x40, 0xcc, 0x99],
};
#[cfg(test)]
const GUID_VIDEO_BRIGHTNESS: Guid = Guid {
    data1: 0xaded_5e82,
    data2: 0xb909,
    data3: 0x4619,
    data4: [0x99, 0x49, 0xf5, 0xd7, 0x1d, 0xac, 0x0b, 0xcb],
};
#[cfg(test)]
const GUID_VIDEO_IDLE: Guid = Guid {
    data1: 0x3c0b_c021,
    data2: 0xc8a8,
    data3: 0x4e07,
    data4: [0xa9, 0x73, 0x6b, 0x14, 0xcb, 0xcb, 0x2b, 0x7e],
};
#[cfg(test)]
const GUID_SLEEP_SUBGROUP: Guid = Guid {
    data1: 0x238c_9fa8, data2: 0x0aad, data3: 0x41ed,
    data4: [0x83, 0xf4, 0x97, 0xbe, 0x24, 0x2c, 0x8f, 0x20],
};
#[cfg(test)]
const GUID_DISK_SUBGROUP: Guid = Guid {
    data1: 0x0012_ee47, data2: 0x9041, data3: 0x4b5d,
    data4: [0x9b, 0x77, 0x53, 0x5f, 0xba, 0x8b, 0x14, 0x42],
};
#[cfg(test)]
const GUID_BATTERY_SUBGROUP: Guid = Guid {
    data1: 0x2a73_7441, data2: 0x1930, data3: 0x4402,
    data4: [0x8d, 0x77, 0xb2, 0xbe, 0xbb, 0xa3, 0x08, 0xa3],
};
#[cfg(test)]
const GUID_PCIEXPRESS_SUBGROUP: Guid = Guid {
    data1: 0x501a_4d13, data2: 0x42af, data3: 0x4429,
    data4: [0x9f, 0xd1, 0xa8, 0x21, 0x8c, 0x26, 0x8e, 0x20],
};
#[cfg(test)]
const GUID_BUTTONS_SUBGROUP: Guid = Guid {
    data1: 0x4f97_1e89, data2: 0xeebd, data3: 0x4455,
    data4: [0xa8, 0xde, 0x9e, 0x59, 0x04, 0x0e, 0x73, 0x47],
};
/// 测试用只读子系统白名单（用于逐项对比写入前后是否被误改）
#[cfg(test)]
const TEST_SUBGROUPS: &[(Guid, &str)] = &[
    (GUID_VIDEO_SUBGROUP, "显示/视频"),
    (GUID_SLEEP_SUBGROUP, "睡眠"),
    (GUID_PROCESSOR_SUBGROUP, "处理器"),
    (GUID_DISK_SUBGROUP, "硬盘"),
    (GUID_BATTERY_SUBGROUP, "电池"),
    (GUID_PCIEXPRESS_SUBGROUP, "PCIe"),
    (GUID_BUTTONS_SUBGROUP, "电源按钮/机盖"),
];
#[cfg(test)]
const ACCESS_INDIVIDUAL_SETTING: u32 = 18;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct SchemePref {
    subgroup: Guid,
    setting: Guid,
    ac: Option<u32>,
    dc: Option<u32>,
}

#[cfg(test)]
fn subgroup_name(subgroup: &Guid) -> &'static str {
    TEST_SUBGROUPS
        .iter()
        .find(|(g, _)| g == subgroup)
        .map(|(_, n)| *n)
        .unwrap_or("其它")
}

/// 测试专用：枚举方案下指定子系统的全部设置 GUID（只读，不用于任何控制写入）
#[cfg(test)]
fn enum_guids(scheme: &Guid, subgroup: Option<&Guid>, access: u32) -> Vec<Guid> {
    #[link(name = "powrprof")]
    extern "system" {
        fn PowerEnumerate(
            root_key: *mut c_void,
            scheme: *const Guid,
            subgroup: *const Guid,
            access: u32,
            index: u32,
            buffer: *mut u8,
            size: *mut u32,
        ) -> u32;
    }
    let mut out = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = [0u8; 16];
        let mut size: u32 = buf.len() as u32;
        let st = unsafe {
            PowerEnumerate(
                std::ptr::null_mut(),
                scheme as *const Guid,
                subgroup.map(|g| g as *const Guid).unwrap_or(std::ptr::null()),
                access,
                index,
                buf.as_mut_ptr(),
                &mut size,
            )
        };
        if st != 0 || size < 16 {
            break;
        }
        // Guid 需要 4 字节对齐，从字节缓冲安全读取
        let g = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const Guid) };
        out.push(g);
        index += 1;
        if index > 512 {
            break;
        }
    }
    out
}

fn read_setting_pref(scheme: &Guid, subgroup: &Guid, setting: &Guid) -> SchemePref {
    let mut ac = 0u32;
    let mut dc = 0u32;
    let ac_ok = unsafe {
        PowerReadACValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, &mut ac) == 0
    };
    let dc_ok = unsafe {
        PowerReadDCValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, &mut dc) == 0
    };
    SchemePref {
        subgroup: *subgroup,
        setting: *setting,
        ac: ac_ok.then_some(ac),
        dc: dc_ok.then_some(dc),
    }
}

/// 测试专用：读取一个方案下白名单子系统的所有可读 AC/DC 子设置（只读对比）
#[cfg(test)]
fn read_scheme_prefs(scheme: &Guid) -> Vec<SchemePref> {
    let mut prefs = Vec::new();
    for (subgroup, _) in TEST_SUBGROUPS {
        for setting in enum_guids(scheme, Some(subgroup), ACCESS_INDIVIDUAL_SETTING) {
            let p = read_setting_pref(scheme, subgroup, &setting);
            if p.ac.is_some() || p.dc.is_some() {
                prefs.push(p);
            }
        }
    }
    prefs
}

/// 把一组子设置写入目标方案，返回成功写入的设置项数
fn write_scheme_prefs(scheme: &Guid, prefs: &[SchemePref]) -> usize {
    let mut written = 0usize;
    for pref in prefs {
        let mut ok_any = false;
        if let Some(ac) = pref.ac {
            let st = unsafe {
                PowerWriteACValueIndex(std::ptr::null_mut(), scheme, &pref.subgroup, &pref.setting, ac)
            };
            if st == 0 {
                ok_any = true;
            }
        }
        if let Some(dc) = pref.dc {
            let st = unsafe {
                PowerWriteDCValueIndex(std::ptr::null_mut(), scheme, &pref.subgroup, &pref.setting, dc)
            };
            if st == 0 {
                ok_any = true;
            }
        }
        if ok_any {
            written += 1;
        }
    }
    written
}

/// 软件功耗目标可写的处理器子设置：最小/最大状态、最小/最大核心数、睿频模式
const CPU_CAP_SETTINGS: [Guid; 5] = [
    GUID_PROCTHROTTLEMIN,
    GUID_PROCTHROTTLEMAX,
    GUID_CPMINCORES,
    GUID_CPMAXCORES,
    GUID_PERFBOOSTMODE,
];

/// 读取当前方案里上述 5 项处理器设置的原始 AC/DC 值（不支持的项跳过），用于目标解除/退出时恢复
fn read_cpu_cap_backup(scheme: &Guid) -> Vec<SchemePref> {
    CPU_CAP_SETTINGS
        .iter()
        .map(|setting| read_setting_pref(scheme, &GUID_PROCESSOR_SUBGROUP, setting))
        .filter(|p| p.ac.is_some() || p.dc.is_some())
        .collect()
}

/// 根据备份的原始项构造限制档目标值（只写原方案中原本存在的 AC/DC 通道）
fn build_cpu_cap_target(original: &[SchemePref], profile: &CpuCapProfile) -> Vec<SchemePref> {
    original
        .iter()
        .filter_map(|p| {
            let value = if p.setting == GUID_PROCTHROTTLEMIN {
                5u32
            } else if p.setting == GUID_PROCTHROTTLEMAX {
                profile.max_pct as u32
            } else if p.setting == GUID_CPMINCORES || p.setting == GUID_CPMAXCORES {
                profile.cores_pct as u32
            } else if p.setting == GUID_PERFBOOSTMODE {
                profile.boost_mode as u32
            } else {
                return None;
            };
            let mut q = *p;
            q.ac = p.ac.map(|_| value);
            q.dc = p.dc.map(|_| value);
            Some(q)
        })
        .collect()
}

// ---------------- 处理器限制档备份持久化（异常退出恢复用） ----------------
// 仅备份/恢复处理器子组的 5 项设置和所属方案 GUID，不涉及显示、睡眠、硬盘、电池、PCIe、按钮等任何设置。
fn cpu_setting_label(g: &Guid) -> &'static str {
    if *g == GUID_PROCTHROTTLEMIN {
        "最小处理器状态"
    } else if *g == GUID_PROCTHROTTLEMAX {
        "最大处理器状态"
    } else if *g == GUID_CPMINCORES {
        "最少核心数"
    } else if *g == GUID_CPMAXCORES {
        "最多核心数"
    } else if *g == GUID_PERFBOOSTMODE {
        "睿频模式"
    } else {
        "处理器设置"
    }
}

fn guid_to_text(g: &Guid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

/// 兼容 GUID 最后一段 12 位十六进制（6 字节）
fn parse_guid_text(s: &str) -> Option<Guid> {
    let parts: Vec<&str> = s.trim().split('-').collect();
    if parts.len() != 5 || parts[4].len() != 12 {
        return None;
    }
    let data1 = u32::from_str_radix(parts[0], 16).ok()?;
    let data2 = u16::from_str_radix(parts[1], 16).ok()?;
    let data3 = u16::from_str_radix(parts[2], 16).ok()?;
    let d4_1 = u16::from_str_radix(parts[3], 16).ok()?;
    let tail = u64::from_str_radix(parts[4], 16).ok()?;
    let bytes = tail.to_be_bytes();
    Some(Guid {
        data1,
        data2,
        data3,
        data4: [
            (d4_1 >> 8) as u8,
            (d4_1 & 0xff) as u8,
            bytes[2],
            bytes[3],
            bytes[4],
            bytes[5],
            bytes[6],
            bytes[7],
        ],
    })
}

fn cpu_backup_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("cpu_cap_backup.json")
}

fn save_cpu_cap_backup(data_dir: &Path, scheme: &Guid, prefs: &[SchemePref]) -> anyhow::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let arr: Vec<serde_json::Value> = prefs
        .iter()
        .map(|p| {
            serde_json::json!({
                "setting": guid_to_text(&p.setting),
                "ac": p.ac,
                "dc": p.dc,
            })
        })
        .collect();
    let body = serde_json::json!({
        "scheme": guid_to_text(scheme),
        "prefs": arr,
    });
    let path = cpu_backup_path(data_dir);
    let tmp = data_dir.join("cpu_cap_backup.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&body)?)?;
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn load_cpu_cap_backup(data_dir: &Path) -> Option<(Guid, Vec<SchemePref>)> {
    let txt = std::fs::read_to_string(cpu_backup_path(data_dir)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
    let scheme = parse_guid_text(v.get("scheme")?.as_str()?)?;
    let mut prefs = Vec::new();
    for item in v.get("prefs")?.as_array()? {
        let sg = parse_guid_text(item.get("setting")?.as_str()?)?;
        // 只接受已知的处理器 5 项，防止损坏文件写入其它设置
        if !CPU_CAP_SETTINGS.iter().any(|g| *g == sg) {
            continue;
        }
        let ac = item.get("ac").and_then(|x| x.as_u64()).map(|x| x as u32);
        let dc = item.get("dc").and_then(|x| x.as_u64()).map(|x| x as u32);
        if ac.is_some() || dc.is_some() {
            prefs.push(SchemePref { subgroup: GUID_PROCESSOR_SUBGROUP, setting: sg, ac, dc });
        }
    }
    if prefs.is_empty() {
        return None;
    }
    Some((scheme, prefs))
}

fn cpu_prefs_match(scheme: &Guid, prefs: &[SchemePref]) -> bool {
    prefs.iter().all(|p| {
        let cur = read_setting_pref(scheme, &p.subgroup, &p.setting);
        cur.ac == p.ac && cur.dc == p.dc
    })
}

fn write_and_verify_cpu_prefs(scheme: &Guid, prefs: &[SchemePref]) -> (usize, bool) {
    let mut written = write_scheme_prefs(scheme, prefs);
    if written < prefs.len() || !cpu_prefs_match(scheme, prefs) {
        // Windows 偶尔在写入后立即读回时仍返回旧值，重写一次再逐项回读校验
        written = write_scheme_prefs(scheme, prefs);
    }
    let ok = written >= prefs.len() && cpu_prefs_match(scheme, prefs);
    (written, ok)
}

/// 写入处理器 5 项 → 重新激活“同一个”当前电源方案让策略立即生效 → 逐项回读校验；若激活过程重算了隐藏项则重写并再次校验。
/// 只激活当前方案自身（不切换到平衡/其它方案、不设置叠加层、不写显示/睡眠/硬盘/电池/PCIe/按钮等任何子设置）。
fn apply_cpu_prefs_and_verify(scheme: &Guid, prefs: &[SchemePref]) -> (usize, bool) {
    let mut last = (0usize, false);
    for _attempt in 0..2 {
        let (written, _) = write_and_verify_cpu_prefs(scheme, prefs);
        let st = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), scheme) };
        if st != 0 {
            return (written, false);
        }
        let ok = written >= prefs.len() && cpu_prefs_match(scheme, prefs);
        last = (written, ok);
        if ok {
            return last;
        }
    }
    last
}

fn cpu_prefs_summary(scheme: &Guid, prefs: &[SchemePref]) -> String {
    let mut parts = Vec::new();
    for p in prefs {
        let cur = read_setting_pref(scheme, &p.subgroup, &p.setting);
        let fmt = |v: Option<u32>| v.map(|x| format!("{x}%")).unwrap_or_else(|| "N/A".into());
        parts.push(format!(
            "{} AC {} / DC {}",
            cpu_setting_label(&p.setting),
            fmt(cur.ac),
            fmt(cur.dc)
        ));
    }
    parts.join("、")
}

/// 只读取显示子系统里的亮度/关屏项（真机冒烟断言用，不参与任何写入）
#[cfg(test)]
fn read_display_pref(scheme: &Guid, setting: &Guid) -> SchemePref {
    read_setting_pref(scheme, &GUID_VIDEO_SUBGROUP, setting)
}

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

/// 只用于日志的可读标签（不参与任何控制逻辑）。
fn guid_name(g: &Guid) -> &'static str {
    const HIGH_PERF: Guid = Guid { data1: 0x8c5e_7fda, data2: 0xe8bf, data3: 0x4a96, data4: [0x9a, 0x85, 0xa6, 0xe2, 0x3a, 0x8c, 0x63, 0x5c] };
    const POWER_SAVER: Guid = Guid { data1: 0xa184_1308, data2: 0x3541, data3: 0x4fab, data4: [0xbc, 0x81, 0xf7, 0x15, 0x56, 0xf2, 0x0b, 0x4a] };
    const ULTIMATE_PERF_TEMPLATE: Guid = Guid { data1: 0xe9a4_2b02, data2: 0xd5df, data3: 0x448d, data4: [0xaa, 0x00, 0x03, 0xf1, 0x47, 0x49, 0xeb, 0x61] };
    if *g == SCHEME_BALANCED {
        "平衡"
    } else if *g == HIGH_PERF {
        "高性能"
    } else if *g == POWER_SAVER {
        "节能"
    } else if *g == ULTIMATE_PERF_TEMPLATE {
        "卓越性能模板"
    } else {
        "当前电源方案"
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
/// 返回 (pid, adapter_key, engine_key, engtype)：
/// - adapter_key = `luid_...`（同一适配器的引擎共享）
/// - engine_key  = `luid_..._phys_0_eng_0`（不含 pid，便于跨进程累加同一引擎）
fn parse_engine_instance(name: &str) -> Option<(u32, String, String, String)> {
    let lower = name.to_ascii_lowercase();
    let engtype_pos = lower.find("_engtype_")?;
    let engtype = lower[engtype_pos + "_engtype_".len()..].to_string();
    let prefix = &lower[..engtype_pos];
    let pid_pos = prefix.find("pid_")?;
    let rest = &prefix[pid_pos + 4..];
    let pid_end = rest.find('_').unwrap_or(rest.len());
    let pid: u32 = rest[..pid_end].parse().ok()?;
    let luid_pos = prefix.find("luid_")?;
    let engine_key = prefix[luid_pos..].to_string();
    let adapter_key = engine_key.split("_phys_").next().unwrap_or(&engine_key).to_string();
    Some((pid, adapter_key, engine_key, engtype))
}

/// NPU 引擎类型识别：
/// - 驱动可能把 NPU 活动暴露为 engtype_neural（部分机型/驱动）或 engtype_compute（如 Core Ultra 256V 的 AI Boost）；
/// - compute 只有在“该适配器没有 3D 引擎”时才视为 NPU，避免把核显/独显的通用计算算到 NPU 头上。
fn is_npu_engine(engtype: &str, adapter_key: &str, gpu_adapters: &HashSet<String>) -> bool {
    engtype == "neural" || (engtype == "compute" && !gpu_adapters.contains(adapter_key))
}

pub struct WindowsBackend {
    pdh: Option<PdhQuery>,
    idx_gpu: usize,
    idx_energy: usize,
    idx_thermal: usize,
    npu_present: bool,
    prev_cpu: Option<(u64, u64, u64)>, // idle, kernel, user
    /// 配置/日志目录：用于持久化处理器限制档原值备份，异常退出后下次启动自动恢复
    data_dir: std::path::PathBuf,
    /// 待引擎写入 JSONL 的事件（处理器限制档写入/恢复/异常残留恢复等）
    events: Vec<String>,
    /// 处理器限制档是否已写入，以及当时写入的方案与原值备份（仅处理器子组 5 项）
    cpu_cap_engaged: bool,
    cpu_cap_profile: Option<CpuCapProfile>,
    cpu_cap_scheme: Option<Guid>,
    cpu_cap_backup: Option<Vec<SchemePref>>,
    throttled: HashSet<u32>,
    last_active_pids: Vec<u32>,
    last_sample_ts: u64,
    notes: Vec<String>,
}

impl WindowsBackend {
    pub fn new(data_dir: &Path) -> Self {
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

        let mut b = Self {
            pdh,
            idx_gpu,
            idx_energy,
            idx_thermal,
            npu_present,
            prev_cpu: None,
            data_dir: data_dir.to_path_buf(),
            events: Vec::new(),
            cpu_cap_engaged: false,
            cpu_cap_profile: None,
            cpu_cap_scheme: None,
            cpu_cap_backup: None,
            throttled: HashSet::new(),
            last_active_pids: Vec::new(),
            last_sample_ts: 0,
            notes,
        };
        // 上次被强杀/崩溃时留下的处理器限制档：按落盘备份自动恢复原值（不改动其它电源设置）
        b.recover_stale_cpu_cap();
        b
    }

    /// 启动时检查上次异常退出遗留的处理器限制档备份；存在则把原值写回原方案并回读校验。
    fn recover_stale_cpu_cap(&mut self) {
        let path = cpu_backup_path(&self.data_dir);
        if !path.exists() {
            return;
        }
        match load_cpu_cap_backup(&self.data_dir) {
            Some((scheme, prefs)) => {
                let (written, ok) = apply_cpu_prefs_and_verify(&scheme, &prefs);
                let _ = std::fs::remove_file(&path);
                if ok {
                    self.push_event(format!(
                        "检测到上次异常退出残留的处理器限制档：已恢复方案「{}」的处理器设置（写回 {}/{} 项：{}）",
                        guid_name(&scheme),
                        written,
                        prefs.len(),
                        cpu_prefs_summary(&scheme, &prefs)
                    ));
                } else {
                    self.push_event(format!(
                        "检测到上次异常退出残留的处理器限制档，但恢复校验未通过（写回 {}/{} 项）；请检查电源方案「{}」的处理器设置",
                        written,
                        prefs.len(),
                        guid_name(&scheme)
                    ));
                }
            }
            None => {
                let _ = std::fs::remove_file(&path);
                self.push_event("处理器限制档残留备份文件无法解析，已忽略并删除".to_string());
            }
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

    /// 直接在“当前活动电源方案”的处理器子组写入限制档（最小/最大处理器状态、核心数上限、睿频模式），
    /// 并逐项回读校验；不切换基础电源方案、不设置叠加层、不修改亮度/息屏/睡眠/硬盘/电池/PCIe/按钮等任何设置。
    /// 原值备份在写入前落盘到 data_dir，进程被强杀/崩溃后下次启动可自动恢复。
    fn apply_cpu_cap(&mut self, profile: CpuCapProfile, reason: &str) -> anyhow::Result<()> {
        let mut cur = unsafe { get_active_scheme() }
            .ok_or_else(|| anyhow::anyhow!("读取当前电源方案失败，无法写入处理器限制档"))?;
        if self.cpu_cap_engaged && self.cpu_cap_scheme != Some(cur) {
            self.release_cpu_cap("用户切换了电源方案");
            cur = unsafe { get_active_scheme() }
                .ok_or_else(|| anyhow::anyhow!("切换电源方案后读取当前方案失败"))?;
        }
        if self.cpu_cap_engaged
            && self.cpu_cap_scheme == Some(cur)
            && self.cpu_cap_profile == Some(profile)
        {
            return Ok(());
        }
        let reuse_backup = self.cpu_cap_engaged && self.cpu_cap_scheme == Some(cur);
        let original = if reuse_backup {
            self.cpu_cap_backup.clone().unwrap_or_else(|| read_cpu_cap_backup(&cur))
        } else {
            read_cpu_cap_backup(&cur)
        };
        let target = build_cpu_cap_target(&original, &profile);
        if target.len() < 2 {
            return Err(anyhow::anyhow!("处理器限制档可写设置不足（仅 {} 项）", target.len()));
        }
        // 先落盘原值备份：之后任何一步失败或进程被强杀，都不会丢失原值（备份失败则不写入限制档）
        if let Err(e) = save_cpu_cap_backup(&self.data_dir, &cur, &original) {
            return Err(anyhow::anyhow!("处理器限制档原值备份落盘失败，未修改电源设置：{e}"));
        }
        // 写入后在当前方案上重新激活同一方案使策略立即生效（不切换基础方案/不改任何显示或睡眠设置），并逐项回读校验
        let (written, ok) = apply_cpu_prefs_and_verify(&cur, &target);
        if !ok {
            // 回读校验不通过：立即尝试写回原值并回报真实失败原因，不再把“API 返回成功”当成生效
            let (_, rollback_ok) = apply_cpu_prefs_and_verify(&cur, &original);
            let _ = std::fs::remove_file(cpu_backup_path(&self.data_dir));
            if rollback_ok {
                self.cpu_cap_engaged = false;
                self.cpu_cap_profile = None;
                self.cpu_cap_scheme = None;
                self.cpu_cap_backup = None;
            }
            return Err(anyhow::anyhow!(
                "处理器限制档写入后回读校验失败（{}；成功写入 {}/{} 项，原值回滚{}）；实际回读：{}",
                profile.label(),
                written,
                target.len(),
                if rollback_ok { "成功" } else { "失败" },
                cpu_prefs_summary(&cur, &target)
            ));
        }
        self.cpu_cap_engaged = true;
        self.cpu_cap_profile = Some(profile);
        self.cpu_cap_scheme = Some(cur);
        self.cpu_cap_backup = Some(original.clone());
        self.push_event(format!(
            "{}：已在当前方案「{}」写入处理器限制档（{}，最小处理器状态 5%）；写入后逐项回读校验通过：{}；不改 NPU 硬限幅，不切换电源方案、不改动亮度/息屏/睡眠等其它设置；解除或退出时恢复原值",
            reason,
            guid_name(&cur),
            profile.label(),
            cpu_prefs_summary(&cur, &target)
        ));
        Ok(())
    }

    /// 解除处理器限制档：仅把备份的处理器子组 5 项原值写回原方案并回读校验，删除落盘备份；不切换/激活其它方案。
    fn release_cpu_cap(&mut self, reason: &str) {
        if !self.cpu_cap_engaged {
            return;
        }
        let scheme = self.cpu_cap_scheme;
        let backup = self.cpu_cap_backup.take();
        if let (Some(scheme), Some(backup)) = (scheme, backup) {
            let (written, ok) = apply_cpu_prefs_and_verify(&scheme, &backup);
            let _ = std::fs::remove_file(cpu_backup_path(&self.data_dir));
            if ok {
                self.push_event(format!(
                    "{}：已恢复方案「{}」的处理器设置（写回 {}/{} 项并逐项回读一致：{}）",
                    reason,
                    guid_name(&scheme),
                    written,
                    backup.len(),
                    cpu_prefs_summary(&scheme, &backup)
                ));
            } else {
                self.push_event(format!(
                    "{}：恢复方案「{}」的处理器设置校验未通过（写回 {}/{} 项，实际回读：{}）；已保留备份文件以便下次启动重试",
                    reason,
                    guid_name(&scheme),
                    written,
                    backup.len(),
                    cpu_prefs_summary(&scheme, &backup)
                ));
                // 恢复未成功：把备份文件保留下来，下次启动自动重试
                let _ = save_cpu_cap_backup(&self.data_dir, &scheme, &backup);
            }
        }
        self.cpu_cap_engaged = false;
        self.cpu_cap_profile = None;
        self.cpu_cap_scheme = None;
    }
    fn apply_ecoqos(&mut self, enabled: bool) {
        let active_pids: Vec<u32> = self.last_active_pids.clone();
        if enabled {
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
    }

    fn push_event(&mut self, msg: impl Into<String>) {
        self.events.push(msg.into());
        if self.events.len() > 16 {
            self.events.remove(0);
        }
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
        let mut gpu_3d_pct: Option<f32> = None;
        let mut video_codec_pct: Option<f32> = None;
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
            // 先找出哪些适配器带 3D 引擎（核显/独显），用于区分 compute 引擎归属
            let mut gpu_adapters: HashSet<String> = HashSet::new();
            for (name, _val) in &rows {
                if let Some((_, adapter_key, _, engtype)) = parse_engine_instance(name) {
                    if engtype == "3d" {
                        gpu_adapters.insert(adapter_key);
                    }
                }
            }
            let mut groups: BTreeMap<String, f32> = BTreeMap::new();
            let mut per_pid: BTreeMap<u32, BTreeMap<String, f32>> = BTreeMap::new();
            let mut g3d_groups: BTreeMap<String, f32> = BTreeMap::new();
            let mut video_groups: BTreeMap<String, f32> = BTreeMap::new();
            for (name, val) in rows {
                if val <= 0.0 {
                    continue;
                }
                if let Some((pid, adapter_key, engine_key, engtype)) = parse_engine_instance(&name) {
                    if is_npu_engine(&engtype, &adapter_key, &gpu_adapters) {
                        let e = groups.entry(engine_key.clone()).or_insert(0.0);
                        *e += val as f32;
                        let pe = per_pid.entry(pid).or_default();
                        let e2 = pe.entry(engine_key).or_insert(0.0);
                        *e2 += val as f32;
                    } else if engtype == "3d" {
                        let e = g3d_groups.entry(engine_key).or_insert(0.0);
                        *e += val as f32;
                    } else if matches!(engtype.as_str(), "videodecode" | "videoencode" | "videoprocessing") {
                        let e = video_groups.entry(engine_key).or_insert(0.0);
                        *e += val as f32;
                    }
                }
            }
            let max_group = |m: &BTreeMap<String, f32>| -> Option<f32> {
                if m.is_empty() {
                    None
                } else {
                    Some(m.values().cloned().fold(0.0f32, f32::max).clamp(0.0, 100.0))
                }
            };
            gpu_3d_pct = max_group(&g3d_groups).map(round2);
            video_codec_pct = max_group(&video_groups).map(round2);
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
            notes.push("当前没有 NPU 活动实例（engtype_neural 或非 GPU 适配器上的 engtype_compute 均无读数）".into());
        }
        if temp_c.is_some() {
            notes.push("温度为 Windows 热区计数器读数，并非 NPU 专用温度".into());
        }
        if let Some(profile) = self.cpu_cap_profile {
            notes.push(format!(
                "已启用处理器限制档（{}，最小 5%）：仅在当前电源方案上直接限频/限核/关睿频，不切换方案、不改动亮度/息屏/睡眠等设置；解除、切换档位或退出后自动恢复原值",
                profile.label(),
            ));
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
            gpu_3d_pct,
            video_codec_pct,
            on_ac,
            battery_pct,
            npu_processes,
            notes,
        })
    }

    fn apply(&mut self, action: &Action) -> anyhow::Result<()> {
        let mut errs: Vec<String> = Vec::new();
        // 只控处理器：软件功耗目标的限制档优先，其次为 1–5 档自身的处理器限制档（5 档 = None 恢复原值）。
        // 不切基础电源方案、不设置电源模式叠加层、不读写显示/睡眠/硬盘/电池/PCIe/按钮等任何子设置。
        let cap = action.cpu_cap.or(action.level_cap);
        if let Some(profile) = cap {
            let reason = if action.cpu_cap.is_some() {
                "软件功耗目标".to_string()
            } else {
                format!("{} 档", action.level)
            };
            if let Err(e) = self.apply_cpu_cap(profile, &reason) {
                errs.push(e.to_string());
            }
        } else {
            self.release_cpu_cap("恢复处理器默认限制");
        }
        self.apply_ecoqos(action.ecoqos);
        if errs.is_empty() {
            Ok(())
        } else {
            Err(anyhow::anyhow!(errs.join("; ")))
        }
    }
    fn restore(&mut self) {
        // 只恢复处理器限制档原值与进程 EcoQoS；不切电源方案、不写叠加层、不触碰亮度/息屏/睡眠等设置
        self.release_cpu_cap("应用退出恢复");
        let pids: Vec<u32> = self.throttled.iter().copied().collect();
        for pid in pids {
            let _ = self.set_ecoqos(pid, false);
        }
        self.throttled.clear();
    }
    fn drain_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.events)
    }

    fn set_scenario(&mut self, _scenario: &str) {}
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
mod engine_tests {
    use super::{is_npu_engine, parse_engine_instance};
    use std::collections::HashSet;

    #[test]
    fn engine_instance_key_groups_by_adapter_engine_without_pid() {
        let a = parse_engine_instance("pid_14116_luid_0x00000000_0x0000b92a_phys_0_eng_0_engtype_compute").unwrap();
        let b = parse_engine_instance("pid_999_luid_0x00000000_0x0000b92a_phys_0_eng_0_engtype_compute").unwrap();
        assert_eq!(a.0, 14116);
        assert_eq!(b.0, 999);
        assert_eq!(a.1, b.1, "同一适配器的 adapter_key 应一致");
        assert_eq!(a.2, b.2, "同一引擎的 engine_key 不应包含 pid");
        assert_eq!(a.3, "compute");
    }

    #[test]
    fn npu_engine_detects_neural_and_non_gpu_compute_adapter() {
        let mut gpu: HashSet<String> = HashSet::new();
        gpu.insert("luid_0x00000000_0x0000b4a1".to_string());
        // 部分驱动直接暴露 neural
        assert!(is_npu_engine("neural", "luid_0x00000000_0x0000b92a", &gpu));
        // Core Ultra 256V 的 AI Boost 暴露为独立适配器上的 compute
        assert!(is_npu_engine("compute", "luid_0x00000000_0x0000b92a", &gpu));
        // 带 3D 引擎的适配器（核显/独显）上的 compute 不算 NPU
        assert!(!is_npu_engine("compute", "luid_0x00000000_0x0000b4a1", &gpu));
        assert!(!is_npu_engine("3d", "luid_0x00000000_0x0000b4a1", &gpu));
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;
    use std::time::Duration;

    const GUID_STANDBYIDLE_TEST: Guid = Guid { data1: 0x29f6_c1db, data2: 0x86da, data3: 0x48c5, data4: [0x9f, 0xdb, 0xf2, 0xb6, 0x7b, 0x1f, 0x44, 0xda] };
    #[test]
    #[ignore = "真机冒烟：只写当前电源方案处理器设置并恢复，验证不改方案/亮度/息屏/睡眠"]
    fn real_backend_smoke() {
        let dir = std::env::temp_dir().join(format!("nputune_real_smoke_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut b = WindowsBackend::new(&dir);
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

        let orig_scheme = unsafe { get_active_scheme() }.expect("应能读取当前电源方案");
        let orig_bright = read_display_pref(&orig_scheme, &GUID_VIDEO_BRIGHTNESS);
        let orig_idle = read_display_pref(&orig_scheme, &GUID_VIDEO_IDLE);
        let orig_sleep = read_setting_pref(&orig_scheme, &GUID_SLEEP_SUBGROUP, &GUID_STANDBYIDLE_TEST);
        let orig_cpu = read_cpu_cap_backup(&orig_scheme);
        let orig_prefs = read_scheme_prefs(&orig_scheme);
        assert!(!orig_cpu.is_empty(), "应读到处理器子组 5 项设置");

        let a1 = Action::from_level(1);
        b.apply(&a1).expect("apply level1");
        let apply_events = b.drain_events();
        for ev in &apply_events {
            println!("EVENT {}", ev);
        }
        assert!(apply_events.iter().any(|e| e.contains("写入处理器限制档") && e.contains("回读校验通过")), "应记录处理器限制档写入并回读通过");
        let cur_scheme = unsafe { get_active_scheme() }.unwrap();
        assert_eq!(cur_scheme, orig_scheme, "只写处理器设置，不得切换基础电源方案");
        let after1 = read_cpu_cap_backup(&cur_scheme);
        let val = |g: Guid| after1.iter().find(|p| p.setting == g).copied();
        assert_eq!(val(GUID_PROCTHROTTLEMIN).and_then(|p| p.ac), Some(5));
        assert_eq!(val(GUID_PROCTHROTTLEMAX).and_then(|p| p.ac), Some(15));
        assert_eq!(val(GUID_CPMINCORES).and_then(|p| p.ac), Some(15));
        assert_eq!(val(GUID_CPMAXCORES).and_then(|p| p.ac), Some(15));
        assert_eq!(val(GUID_PERFBOOSTMODE).and_then(|p| p.ac), Some(0));
        assert_eq!(read_display_pref(&cur_scheme, &GUID_VIDEO_BRIGHTNESS), orig_bright, "屏幕亮度不得变化");
        assert_eq!(read_display_pref(&cur_scheme, &GUID_VIDEO_IDLE), orig_idle, "关屏超时不得变化");
        assert_eq!(read_setting_pref(&cur_scheme, &GUID_SLEEP_SUBGROUP, &GUID_STANDBYIDLE_TEST), orig_sleep, "睡眠超时不得变化");
        // 除处理器 5 项外，其余子设置逐项不得变化
        let after1_prefs = read_scheme_prefs(&cur_scheme);
        for p in &orig_prefs {
            if CPU_CAP_SETTINGS.iter().any(|g| *g == p.setting) {
                continue;
            }
            let q = after1_prefs.iter().find(|q| q.subgroup == p.subgroup && q.setting == p.setting);
            assert_eq!(q, Some(p), "非处理器设置不得变化: {:?}/{:?}", subgroup_name(&p.subgroup), p.setting);
        }

        let a5 = Action::from_level(5);
        b.apply(&a5).expect("apply level5");
        let _ = b.drain_events();
        assert_eq!(read_cpu_cap_backup(&cur_scheme), orig_cpu, "5 档应恢复处理器原值");
        assert_eq!(unsafe { get_active_scheme() }.unwrap(), orig_scheme, "5 档不得切换方案");

        b.apply(&a1).expect("re-apply level1");
        let _ = b.drain_events();
        b.restore();
        let restore_events = b.drain_events();
        for ev in &restore_events {
            println!("EVENT {}", ev);
        }
        assert!(restore_events.iter().any(|e| e.contains("已恢复")), "restore 应记录恢复日志");
        assert_eq!(unsafe { get_active_scheme() }.unwrap(), orig_scheme, "restore 后仍是原基础电源方案");
        assert_eq!(read_scheme_prefs(&orig_scheme), orig_prefs, "restore 后原方案子设置逐项恢复");
        assert!(!cpu_backup_path(&dir).exists(), "恢复后应删除落盘备份");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn cpu_backup_roundtrip_and_guid_text() {
        let dir = std::env::temp_dir().join(format!("nputune_backup_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let scheme = Guid { data1: 0x8294_8b79, data2: 0x0f07, data3: 0x4fce, data4: [0x86, 0x1d, 0xda, 0x63, 0xb9, 0xda, 0x2c, 0xe2] };
        assert_eq!(parse_guid_text(&guid_to_text(&scheme)), Some(scheme));
        let prefs = vec![
            SchemePref { subgroup: GUID_PROCESSOR_SUBGROUP, setting: GUID_PROCTHROTTLEMIN, ac: Some(100), dc: Some(5) },
            SchemePref { subgroup: GUID_PROCESSOR_SUBGROUP, setting: GUID_PERFBOOSTMODE, ac: Some(2), dc: None },
            // 非处理器设置即使出现在篡改文件中也必须被忽略
            SchemePref { subgroup: GUID_VIDEO_SUBGROUP, setting: GUID_VIDEO_IDLE, ac: Some(1), dc: Some(1) },
        ];
        save_cpu_cap_backup(&dir, &scheme, &prefs).unwrap();
        let (s, loaded) = load_cpu_cap_backup(&dir).expect("应能读回备份");
        assert_eq!(s, scheme);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0], prefs[0]);
        assert_eq!(loaded[1], prefs[1]);
        assert!(loaded.iter().all(|p| p.subgroup == GUID_PROCESSOR_SUBGROUP));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
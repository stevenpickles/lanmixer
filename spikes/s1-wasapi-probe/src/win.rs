//! Thin, read-only helpers over COM / WASAPI / Win32.
//!
//! Nothing in this module changes a device setting: no default-device,
//! volume, mute or format setters are called anywhere in the probe.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IAudioClient, IAudioClient3, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, SetConsoleCtrlHandler,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{BOOL, GUID, HSTRING, PWSTR, w};

/// Error type for the probe: a message with the failing call's context.
pub type Res<T> = Result<T, String>;

/// Adds context to a `windows::core::Result`, so every HRESULT failure is
/// reported with the call that produced it.
pub trait Ctx<T> {
    fn ctx(self, what: &str) -> Res<T>;
}

impl<T> Ctx<T> for windows::core::Result<T> {
    fn ctx(self, what: &str) -> Res<T> {
        self.map_err(|e| {
            format!(
                "{what} failed: HRESULT 0x{:08X} ({})",
                e.code().0,
                e.message()
            )
        })
    }
}

// ---------------------------------------------------------------- Ctrl+C

// Note: closing the console window (CTRL_CLOSE_EVENT) gives the process only a
// few seconds, and the process exits when this handler returns, so `Drop`
// guards do not run. RUN-ON-C.md tells the user to press Ctrl+C instead.
static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn ctrl_handler(ctrl: u32) -> BOOL {
    if ctrl == CTRL_C_EVENT || ctrl == CTRL_BREAK_EVENT || ctrl == CTRL_CLOSE_EVENT {
        STOP.store(true, Ordering::SeqCst);
        BOOL(1)
    } else {
        BOOL(0)
    }
}

/// Installs a console handler: Ctrl+C sets a flag that every loop polls,
/// so streams are stopped and released by their `Drop` guards.
pub fn install_ctrl_c() -> Res<()> {
    // SAFETY: `ctrl_handler` is a valid `extern "system"` fn for the process lifetime.
    unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), true) }.ctx("SetConsoleCtrlHandler")
}

pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- COM

/// Per-thread COM (MTA) initialisation, undone on drop.
pub struct ComGuard;

impl ComGuard {
    pub fn init() -> Res<Self> {
        // SAFETY: plain COM initialisation for the calling thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        hr.ok().ctx("CoInitializeEx(MTA)")?;
        Ok(ComGuard)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balanced with the successful CoInitializeEx in `init`.
        unsafe { CoUninitialize() };
    }
}

// ---------------------------------------------------------------- QPC

#[derive(Clone, Copy)]
pub struct Qpc {
    pub freq: i64,
}

impl Qpc {
    pub fn new() -> Res<Self> {
        let mut freq = 0i64;
        // SAFETY: valid out pointer.
        unsafe { QueryPerformanceFrequency(&mut freq) }.ctx("QueryPerformanceFrequency")?;
        if freq <= 0 {
            return Err("QueryPerformanceFrequency returned a non-positive frequency".into());
        }
        Ok(Qpc { freq })
    }

    /// Current QPC ticks. QueryPerformanceCounter cannot fail on XP and later;
    /// its result is still checked.
    pub fn now(&self) -> Res<i64> {
        let mut t = 0i64;
        // SAFETY: valid out pointer.
        unsafe { QueryPerformanceCounter(&mut t) }.ctx("QueryPerformanceCounter")?;
        Ok(t)
    }

    pub fn ticks_to_us(&self, ticks: i64) -> f64 {
        ticks as f64 * 1e6 / self.freq as f64
    }
}

// ---------------------------------------------------------------- handles

/// Auto-reset Win32 event, closed on drop.
pub struct Event(pub HANDLE);

impl Event {
    pub fn new() -> Res<Self> {
        // SAFETY: unnamed auto-reset event with default security.
        let h = unsafe { CreateEventW(None, false, false, None) }.ctx("CreateEventW")?;
        Ok(Event(h))
    }

    /// Waits up to `ms`. Returns `Ok(true)` if signalled, `Ok(false)` on timeout.
    pub fn wait(&self, ms: u32) -> Res<bool> {
        // SAFETY: the handle is owned by `self` and valid.
        let r = unsafe { WaitForSingleObject(self.0, ms) };
        if r == WAIT_OBJECT_0 {
            Ok(true)
        } else if r == WAIT_TIMEOUT {
            Ok(false)
        } else {
            Err(format!("WaitForSingleObject returned 0x{:X}", r.0))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by `self` and closed once.
        if let Err(e) = unsafe { CloseHandle(self.0) } {
            eprintln!("warning: CloseHandle failed: {e}");
        }
    }
}

/// MMCSS "Pro Audio" registration for the current thread, reverted on drop.
pub struct Mmcss(Option<HANDLE>);

impl Mmcss {
    /// Best effort: a failure is reported in the result, not fatal.
    pub fn pro_audio() -> (Self, String) {
        let mut idx = 0u32;
        // SAFETY: valid task name literal and out pointer.
        match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx) } {
            Ok(h) => (Mmcss(Some(h)), "Pro Audio (ok)".into()),
            Err(e) => (
                Mmcss(None),
                format!("Pro Audio FAILED: 0x{:08X}", e.code().0),
            ),
        }
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            // SAFETY: handle returned by AvSetMmThreadCharacteristicsW on this thread.
            if let Err(e) = unsafe { AvRevertMmThreadCharacteristics(h) } {
                eprintln!("warning: AvRevertMmThreadCharacteristics failed: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------- formats

pub const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
pub const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_EXTENSIBLE: u16 = 0xFFFE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    F32,
    I16,
    I24,
    I32,
    Unsupported,
}

/// A `WAVEFORMATEX*` allocated by COM, freed with `CoTaskMemFree` on drop.
pub struct CoFormat(pub *mut WAVEFORMATEX);

impl CoFormat {
    pub fn info(&self) -> FormatInfo {
        // SAFETY: non-null pointer from GetMixFormat/GetCurrentSharedModeEnginePeriod,
        // valid until drop. The extensible fields are read only when cbSize says so.
        unsafe { FormatInfo::from_ptr(self.0) }
    }
}

impl Drop for CoFormat {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by COM's task allocator, freed once.
            unsafe { CoTaskMemFree(Some(self.0 as *const _)) };
        }
    }
}

#[derive(Clone, Debug)]
pub struct FormatInfo {
    pub tag: u16,
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub valid_bits: u16,
    pub block_align: u16,
    pub channel_mask: Option<u32>,
    pub sub: Option<GUID>,
    pub kind: SampleKind,
}

impl FormatInfo {
    /// # Safety
    /// `p` must point to a valid `WAVEFORMATEX` (and, when `cbSize >= 22` with
    /// the extensible tag, a valid `WAVEFORMATEXTENSIBLE`).
    pub unsafe fn from_ptr(p: *const WAVEFORMATEX) -> Self {
        // SAFETY: guaranteed by the caller.
        let f = unsafe { std::ptr::read_unaligned(p) };
        let (tag, channels, rate, bits, block_align, cb) = (
            f.wFormatTag,
            f.nChannels,
            f.nSamplesPerSec,
            f.wBitsPerSample,
            f.nBlockAlign,
            f.cbSize,
        );
        let mut valid_bits = bits;
        let mut channel_mask = None;
        let mut sub = None;
        if tag == TAG_EXTENSIBLE && cb >= 22 {
            // SAFETY: cbSize says the extensible tail is present.
            let x = unsafe { std::ptr::read_unaligned(p as *const WAVEFORMATEXTENSIBLE) };
            // SAFETY: every member of the union is a u16.
            valid_bits = unsafe { x.Samples.wValidBitsPerSample };
            channel_mask = Some(x.dwChannelMask);
            sub = Some(x.SubFormat);
        }
        let is_float = tag == TAG_FLOAT || sub == Some(SUBTYPE_FLOAT);
        let is_pcm = tag == TAG_PCM || sub == Some(SUBTYPE_PCM);
        let kind = match (is_float, is_pcm, bits) {
            (true, _, 32) => SampleKind::F32,
            (_, true, 16) => SampleKind::I16,
            (_, true, 24) => SampleKind::I24,
            (_, true, 32) => SampleKind::I32,
            _ => SampleKind::Unsupported,
        };
        FormatInfo {
            tag,
            channels,
            rate,
            bits,
            valid_bits,
            block_align,
            channel_mask,
            sub,
            kind,
        }
    }

    pub fn describe(&self) -> String {
        let mut s = String::new();
        let tag = match self.tag {
            TAG_PCM => "PCM".to_string(),
            TAG_FLOAT => "IEEE_FLOAT".to_string(),
            TAG_EXTENSIBLE => "EXTENSIBLE".to_string(),
            t => format!("0x{t:04X}"),
        };
        let _ = write!(
            s,
            "{} Hz, {} ch, {} bits ({} valid), block {} B, tag {}",
            self.rate, self.channels, self.bits, self.valid_bits, self.block_align, tag
        );
        if let Some(sub) = self.sub {
            let name = if sub == SUBTYPE_FLOAT {
                "float".to_string()
            } else if sub == SUBTYPE_PCM {
                "pcm".to_string()
            } else {
                format!("{sub:?}")
            };
            let _ = write!(s, ", subformat {name}");
        }
        if let Some(m) = self.channel_mask {
            let _ = write!(s, ", mask 0x{m:X}");
        }
        let _ = write!(s, " -> {:?}", self.kind);
        s
    }
}

// ---------------------------------------------------------------- devices

pub struct Endpoint {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub device: IMMDevice,
}

pub fn enumerator() -> Res<IMMDeviceEnumerator> {
    // SAFETY: standard in-proc COM class creation on an initialised thread.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .ctx("CoCreateInstance(MMDeviceEnumerator)")
}

fn take_pwstr(p: PWSTR) -> Res<String> {
    // SAFETY: `p` is a CoTaskMem string from COM; read then freed once.
    unsafe {
        let s = p.to_string().map_err(|e| format!("UTF-16 decode: {e}"));
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn device_id(d: &IMMDevice) -> Res<String> {
    // SAFETY: valid interface; GetId returns a CoTaskMem string.
    let p = unsafe { d.GetId() }.ctx("IMMDevice::GetId")?;
    take_pwstr(p)
}

fn friendly_name(d: &IMMDevice) -> Res<String> {
    // SAFETY: read-only property store access; the PROPVARIANT is cleared.
    unsafe {
        let store = d
            .OpenPropertyStore(STGM_READ)
            .ctx("OpenPropertyStore(STGM_READ)")?;
        let mut pv = store
            .GetValue(&PKEY_Device_FriendlyName)
            .ctx("IPropertyStore::GetValue(FriendlyName)")?;
        let s = PropVariantToStringAlloc(&pv).ctx("PropVariantToStringAlloc");
        PropVariantClear(&mut pv).ctx("PropVariantClear")?;
        take_pwstr(s?)
    }
}

/// Lists active render endpoints, marking the default console endpoint.
pub fn render_endpoints(en: &IMMDeviceEnumerator) -> Res<Vec<Endpoint>> {
    // SAFETY: read-only enumeration on an initialised COM thread.
    let (coll, default_id) = unsafe {
        let coll = en
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ctx("EnumAudioEndpoints(eRender, ACTIVE)")?;
        let def = match en.GetDefaultAudioEndpoint(eRender, eConsole) {
            Ok(d) => Some(device_id(&d)?),
            Err(_) => None, // no default render endpoint: not an error for listing
        };
        (coll, def)
    };
    // SAFETY: valid collection.
    let n = unsafe { coll.GetCount() }.ctx("IMMDeviceCollection::GetCount")?;
    let mut out = Vec::new();
    for i in 0..n {
        // SAFETY: index < count.
        let device = unsafe { coll.Item(i) }.ctx("IMMDeviceCollection::Item")?;
        let id = device_id(&device)?;
        let name = friendly_name(&device).unwrap_or_else(|e| format!("<name unavailable: {e}>"));
        out.push(Endpoint {
            index: i as usize,
            is_default: default_id.as_deref() == Some(id.as_str()),
            id,
            name,
            device,
        });
    }
    Ok(out)
}

/// Selects an endpoint: `None` = default render endpoint; otherwise a list
/// index, an exact endpoint id, or a case-insensitive name substring.
pub fn select_endpoint(en: &IMMDeviceEnumerator, sel: Option<&str>) -> Res<Endpoint> {
    let all = render_endpoints(en)?;
    let found = match sel {
        None => all.into_iter().find(|e| e.is_default),
        Some(s) => {
            if let Ok(i) = s.parse::<usize>() {
                all.into_iter().find(|e| e.index == i)
            } else if let Some(e) = all.iter().position(|e| e.id == s) {
                all.into_iter().nth(e)
            } else {
                let lower = s.to_lowercase();
                let mut m: Vec<Endpoint> = all
                    .into_iter()
                    .filter(|e| e.name.to_lowercase().contains(&lower))
                    .collect();
                if m.len() > 1 {
                    return Err(format!(
                        "--device {s:?} matches {} endpoints; be more specific",
                        m.len()
                    ));
                }
                m.pop()
            }
        }
    };
    found.ok_or_else(|| {
        format!(
            "no active render endpoint matches {:?}",
            sel.unwrap_or("default")
        )
    })
}

/// Re-opens an endpoint by id (used by worker threads with their own COM init).
pub fn device_by_id(en: &IMMDeviceEnumerator, id: &str) -> Res<IMMDevice> {
    let h = HSTRING::from(id);
    // SAFETY: valid enumerator and null-terminated id.
    unsafe { en.GetDevice(&h) }.ctx("IMMDeviceEnumerator::GetDevice")
}

pub fn activate_client(d: &IMMDevice) -> Res<IAudioClient> {
    // SAFETY: valid device; activation of a standard interface.
    unsafe { d.Activate::<IAudioClient>(CLSCTX_ALL, None) }.ctx("IMMDevice::Activate(IAudioClient)")
}

pub fn activate_client3(d: &IMMDevice) -> Res<IAudioClient3> {
    // SAFETY: valid device; activation of a standard interface.
    unsafe { d.Activate::<IAudioClient3>(CLSCTX_ALL, None) }
        .ctx("IMMDevice::Activate(IAudioClient3)")
}

pub fn mix_format(c: &IAudioClient) -> Res<CoFormat> {
    // SAFETY: valid client; the returned pointer is owned by `CoFormat`.
    let p = unsafe { c.GetMixFormat() }.ctx("IAudioClient::GetMixFormat")?;
    if p.is_null() {
        return Err("GetMixFormat returned null".into());
    }
    Ok(CoFormat(p))
}

/// Static, pre-initialisation facts about an endpoint.
#[derive(Clone, Debug)]
pub struct EngineInfo {
    pub mix: FormatInfo,
    pub dev_period_default_hns: i64,
    pub dev_period_min_hns: i64,
    /// (default, fundamental, min, max) frames, or the error text.
    pub engine: Result<(u32, u32, u32, u32), String>,
    /// Current engine period of the endpoint (set by whichever streams are open).
    pub current_engine: Result<u32, String>,
}

pub fn engine_info(d: &IMMDevice) -> Res<EngineInfo> {
    let c = activate_client(d)?;
    let fmt = mix_format(&c)?;
    let mut def = 0i64;
    let mut min = 0i64;
    // SAFETY: valid client and out pointers.
    unsafe { c.GetDevicePeriod(Some(&mut def), Some(&mut min)) }.ctx("GetDevicePeriod")?;
    let (engine, current_engine) = match activate_client3(d) {
        Ok(c3) => {
            let (mut a, mut b, mut cc, mut dd) = (0u32, 0u32, 0u32, 0u32);
            // SAFETY: valid client, valid format pointer, valid out pointers.
            let e =
                unsafe { c3.GetSharedModeEnginePeriod(fmt.0, &mut a, &mut b, &mut cc, &mut dd) }
                    .ctx("GetSharedModeEnginePeriod")
                    .map(|_| (a, b, cc, dd));
            (e, current_engine_period(&c3))
        }
        Err(e) => (Err(e.clone()), Err(e)),
    };
    Ok(EngineInfo {
        mix: fmt.info(),
        dev_period_default_hns: def,
        dev_period_min_hns: min,
        engine,
        current_engine,
    })
}

pub fn current_engine_period(c3: &IAudioClient3) -> Res<u32> {
    let mut p: *mut WAVEFORMATEX = std::ptr::null_mut();
    let mut frames = 0u32;
    // SAFETY: valid client and out pointers; the returned format is freed by CoFormat.
    unsafe { c3.GetCurrentSharedModeEnginePeriod(&mut p, &mut frames) }
        .ctx("GetCurrentSharedModeEnginePeriod")?;
    drop(CoFormat(p));
    Ok(frames)
}

/// Read-only endpoint volume: (scalar 0..1, dB, muted).
pub fn read_volume(d: &IMMDevice) -> Res<(f32, f32, bool)> {
    // SAFETY: read-only getters on a freshly activated interface.
    unsafe {
        let v: IAudioEndpointVolume = d
            .Activate(CLSCTX_ALL, None)
            .ctx("IMMDevice::Activate(IAudioEndpointVolume)")?;
        let s = v
            .GetMasterVolumeLevelScalar()
            .ctx("GetMasterVolumeLevelScalar")?;
        let db = v.GetMasterVolumeLevel().ctx("GetMasterVolumeLevel")?;
        let m = v.GetMute().ctx("GetMute")?;
        Ok((s, db, m.as_bool()))
    }
}

/// "Windows 10.0 build N" via RtlGetVersion (not subject to manifest shims).
pub fn os_version() -> String {
    let mut v = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: valid, size-initialised out struct.
    let st = unsafe { RtlGetVersion(&mut v) };
    if st.is_ok() {
        format!(
            "Windows {}.{} build {}",
            v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber
        )
    } else {
        format!("unknown (RtlGetVersion NTSTATUS 0x{:08X})", st.0)
    }
}

/// Removes the user and machine names from a string before it is recorded.
pub fn redact(s: &str) -> String {
    let mut out = s.to_string();
    for var in ["USERNAME", "COMPUTERNAME", "USERDOMAIN"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.trim();
            if v.len() >= 2 {
                out = replace_ci(&out, v, "<redacted>");
            }
        }
    }
    out
}

fn replace_ci(hay: &str, needle: &str, with: &str) -> String {
    let lh = hay.to_lowercase();
    let ln = needle.to_lowercase();
    if lh.len() != hay.len() || ln.is_empty() {
        // Non-ASCII case folding changed lengths; fall back to exact match.
        return hay.replace(needle, with);
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(pos) = lh[i..].find(&ln) {
        out.push_str(&hay[i..i + pos]);
        out.push_str(with);
        i += pos + ln.len();
    }
    out.push_str(&hay[i..]);
    out
}

pub fn hns_to_ms(h: i64) -> f64 {
    h as f64 / 10_000.0
}

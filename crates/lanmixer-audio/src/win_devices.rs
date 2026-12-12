//! The active render endpoints for `lanmixer --list-devices` (story
//! 632685, SPEC §3.1).
//!
//! Read-only: the endpoints are enumerated, activated, and asked for their
//! mix format and engine periods. Nothing is initialized, so no stream is
//! opened, the engine period does not change and playing audio is not
//! interrupted.

use windows::Win32::Media::Audio::{IAudioClient, IAudioClient3, eRender};

use crate::AudioError;
use crate::wasapi_core::{
    EndpointInfo, NO_MIX_FORMAT, OsError, PeriodInfo, RawFormat, hns_to_frames,
};
use crate::win_common::{
    ComApartment, Ctx, Endpoint, MixFormat, activate, active_endpoints, device_enumerator,
    shared_mode_engine_period,
};

/// The text of a failed call, as the listing prints it.
fn text(e: OsError) -> String {
    AudioError::from(e).to_string()
}

/// The active render endpoints in enumeration order, each with its mix
/// format and engine periods. A failure on one endpoint is kept in that
/// endpoint's field.
///
/// Creates its own COM apartment on the calling thread.
///
/// # Errors
///
/// The OS error of COM initialization or of the enumeration itself.
pub fn list_render_endpoints() -> Result<Vec<EndpointInfo>, AudioError> {
    let _com = ComApartment::init_mta()?;
    let en = device_enumerator()?;
    // A listing tolerates a failed default lookup: it only leaves no
    // endpoint marked (06af49 R3 applies to `output_device = "default"`).
    let all = active_endpoints(&en, eRender, false)?;
    Ok(all.iter().map(describe).collect())
}

fn describe(ep: &Endpoint) -> EndpointInfo {
    let (format, period) =
        match activate::<IAudioClient3>(&ep.device, "IMMDevice::Activate(IAudioClient3)") {
            Ok(c3) => match MixFormat::of(&c3) {
                Ok(mix) => {
                    let raw = mix.raw();
                    let period = shared_mode_engine_period(&c3, &mix)
                        .map(|(default, fundamental, min, max)| PeriodInfo::Engine {
                            rate: raw.rate,
                            default,
                            fundamental,
                            min,
                            max,
                        })
                        .map_err(text);
                    (Ok(raw), period)
                }
                Err(e) => (Err(text(e)), Err(NO_MIX_FORMAT.to_owned())),
            },
            // Any activation error falls back, not only `E_NOINTERFACE`: a
            // listing shows what it can, and if `IAudioClient` fails too
            // its error is printed. The `IAudioClient3` error is dropped
            // when the fallback succeeds.
            Err(_) => device_period_fallback(&ep.device),
        };
    EndpointInfo {
        name: ep.name.clone(),
        id: ep.id.clone(),
        is_default: ep.is_default,
        format,
        period,
    }
}

/// `IAudioClient3` is unavailable: the mix format and the default device
/// period from `IAudioClient`.
fn device_period_fallback(
    device: &windows::Win32::Media::Audio::IMMDevice,
) -> (Result<RawFormat, String>, Result<PeriodInfo, String>) {
    let client: IAudioClient = match activate(device, "IMMDevice::Activate(IAudioClient)") {
        Ok(c) => c,
        Err(e) => return (Err(text(e)), Err(NO_MIX_FORMAT.to_owned())),
    };
    let raw = match MixFormat::of(&client) {
        Ok(m) => m.raw(),
        Err(e) => return (Err(text(e)), Err(NO_MIX_FORMAT.to_owned())),
    };
    let mut default_hns = 0i64;
    // SAFETY: live client; the out pointer is a live, writable local.
    let period = unsafe { client.GetDevicePeriod(Some(&raw mut default_hns), None) }
        .ctx("IAudioClient::GetDevicePeriod")
        .map(|()| PeriodInfo::Device {
            rate: raw.rate,
            default: hns_to_frames(default_hns, raw.rate),
        })
        .map_err(text);
    (Ok(raw), period)
}

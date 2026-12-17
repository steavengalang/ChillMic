//! Audio device discovery.

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Device, Host};

/// Name fragments of known virtual-cable playback endpoints. Audio written to
/// these shows up as a microphone that other apps can select.
const VIRTUAL_CABLE_HINTS: &[&str] = &[
    "cable input",       // VB-Audio VB-CABLE
    "cable-a input",     // VB-Audio Hi-Fi / A+B
    "voicemeeter input", // VB-Audio Voicemeeter
    "virtual audio",     // VirtualDrivers, VAC, ...
    "virtual speaker",
    "blackhole",         // macOS
    "chillmic",            // our own driver, later
];

pub fn name(device: &Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "<unknown>".into())
}

pub fn is_virtual_cable(name: &str) -> bool {
    let lower = name.to_lowercase();
    VIRTUAL_CABLE_HINTS.iter().any(|h| lower.contains(h))
}

pub struct DeviceList {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

pub fn list(host: &Host) -> Result<DeviceList> {
    Ok(DeviceList {
        inputs: host.input_devices()?.map(|d| name(&d)).collect(),
        outputs: host.output_devices()?.map(|d| name(&d)).collect(),
        default_input: host.default_input_device().map(|d| name(&d)),
        default_output: host.default_output_device().map(|d| name(&d)),
    })
}

/// Picks the input device whose name contains `query` (case-insensitive), or
/// the system default microphone. Virtual cables are skipped for the default
/// so we never feed our own output back into ourselves.
pub fn find_input(host: &Host, query: Option<&str>) -> Result<Device> {
    match query {
        Some(q) => find_by_name(host.input_devices()?, q, "input"),
        None => {
            let dev = host
                .default_input_device()
                .ok_or_else(|| anyhow!("no default microphone found"))?;
            if is_virtual_cable(&name(&dev)) {
                return host
                    .input_devices()?
                    .find(|d| !is_virtual_cable(&name(d)))
                    .ok_or_else(|| anyhow!("only virtual microphones found, pass --input"));
            }
            Ok(dev)
        }
    }
}

/// Picks the output device whose name contains `query`, or the first detected
/// virtual cable.
pub fn find_output(host: &Host, query: Option<&str>) -> Result<Device> {
    match query {
        Some(q) => find_by_name(host.output_devices()?, q, "output"),
        None => host
            .output_devices()?
            .find(|d| is_virtual_cable(&name(d)))
            .ok_or_else(|| {
                anyhow!(
                    "no virtual cable found.\n\
                     Install one (e.g. VB-CABLE from https://vb-audio.com/Cable/), \
                     then pick \"CABLE Output\" as the microphone in Zoom/Discord/Meet.\n\
                     Or pass --output <name> (see `chillmic list`)."
                )
            }),
    }
}

/// Picks speakers or headphones to listen on: the default output unless it is
/// a virtual cable, then the first real output.
pub fn find_monitor_output(host: &Host) -> Result<Device> {
    if let Some(d) = host.default_output_device() {
        if !is_virtual_cable(&name(&d)) {
            return Ok(d);
        }
    }
    host.output_devices()?
        .find(|d| !is_virtual_cable(&name(d)))
        .ok_or_else(|| anyhow!("no speakers or headphones found"))
}

/// Exact name match wins; otherwise the first case-insensitive substring match.
fn find_by_name(
    devices: impl Iterator<Item = Device>,
    query: &str,
    kind: &str,
) -> Result<Device> {
    let q = query.to_lowercase();
    let mut partial = None;
    for d in devices {
        let n = name(&d);
        if n == query {
            return Ok(d);
        }
        if partial.is_none() && n.to_lowercase().contains(&q) {
            partial = Some(d);
        }
    }
    partial.ok_or_else(|| anyhow!("no {kind} device matching \"{query}\" (see `chillmic list`)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_cables() {
        assert!(is_virtual_cable("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_virtual_cable("BlackHole 2ch"));
        assert!(!is_virtual_cable("Speakers (Realtek(R) Audio)"));
        assert!(!is_virtual_cable("Microphone Array (AMD Audio Device)"));
    }
}

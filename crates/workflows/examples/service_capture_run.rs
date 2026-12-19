//! Read memory ranges from a camera in service mode, one bounded range at a time.
//!
//!     service_capture_run FACTS.json RANGES.json OUTPUT_DIRECTORY
//!         [--only NAME[,NAME...] | --group runtime|image] [--execute --allow-ram-gate-write]
//!
//! Without `--execute` this reviews the facts and lists the ranges; it opens no
//! device. With it, the only camera write is one configuration RAM byte, the
//! facts' read gate, and only when it reads 0 (it is cleared by removing the
//! battery). No setting, storage, callback or reset guard is touched, and no
//! exit or reset command is sent: remove the battery afterwards. A range is
//! written to OUTPUT_DIRECTORY/NAME.bin as it arrives and is listed in
//! manifest.json with its SHA-256 once complete. Nothing is retried; the first
//! failure stops the run.
//!
//! The camera is chosen by the 04cb:ff80 descriptor and must be the only one.
//! This tool never uses a USB proxy or a shared link.
use fujimod_usb::connection::{self, Connection, DeviceFilter, TransferOptions};
use fujimod_workflows::service_capture::{Facts, Region, UsbIds};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    num::NonZeroU32,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Ranges {
    firmware_id: String,
    firmware_sha256: String,
    ranges: Vec<Extent>,
}
#[derive(Clone, Deserialize)]
struct Extent {
    name: String,
    address: u32,
    size: u32,
    group: String,
}
#[derive(Serialize)]
struct Done {
    name: String,
    address: u32,
    size: u32,
    sha256: String,
    seconds: f64,
}

type Failure = Box<dyn std::error::Error>;

fn main() -> Result<(), Failure> {
    futures_lite::future::block_on(run())
}

async fn run() -> Result<(), Failure> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .map(|at| args.remove(at))
            .is_some()
    };
    let execute = flag("--execute");
    let allowed = flag("--allow-ram-gate-write");
    let mut option = |name: &str| -> Option<Result<String, String>> {
        let at = args.iter().position(|a| a == name)?;
        args.remove(at);
        Some(if at < args.len() {
            Ok(args.remove(at))
        } else {
            Err(format!("{name} needs a value"))
        })
    };
    let only = option("--only").transpose()?;
    let group = option("--group").transpose()?;
    let [facts_path, ranges_path, output] = args.as_slice() else {
        return Err("usage: service_capture_run FACTS.json RANGES.json OUTPUT_DIRECTORY [--only NAME,..|--group runtime|image] [--execute --allow-ram-gate-write]".into());
    };
    let facts = Facts::from_json(&fs::read_to_string(facts_path)?)?;
    let ranges: Ranges = serde_json::from_str(&fs::read_to_string(ranges_path)?)?;
    if ranges.firmware_id != facts.firmware_id || ranges.firmware_sha256 != facts.firmware_sha256 {
        return Err("The ranges and the facts name different firmware".into());
    }
    let wanted: Vec<Extent> = ranges
        .ranges
        .iter()
        .filter(|e| {
            only.as_ref()
                .is_none_or(|names| names.split(',').any(|n| n == e.name))
                && group.as_ref().is_none_or(|g| *g == e.group)
        })
        .cloned()
        .collect();
    if wanted.is_empty() {
        return Err("No range selected".into());
    }
    let review = facts.review();
    println!("{}", serde_json::to_string_pretty(&review)?);
    let total: u64 = wanted.iter().map(|e| u64::from(e.size)).sum();
    for e in &wanted {
        println!(
            "{:<22} {:#010x} + {:#09x}  ({})",
            e.name, e.address, e.size, e.group
        );
    }
    println!("{} ranges, {total} bytes", wanted.len());
    if !review.ready {
        return Err("The facts are incomplete".into());
    }
    if !execute {
        return Ok(());
    }
    // The only write this tool may make is the RAM read gate, byte 0xF7 set to 1. The facts
    // file names it, so pin it here: an edited facts file must not aim the write elsewhere.
    if !facts
        .read_gate
        .as_ref()
        .is_some_and(|g| g.offset == 0xF7 && g.enabled_value == 1 && g.ram_only)
    {
        return Err(
            "The facts' read gate is not the RAM byte 0xF7 = 1 this tool is limited to".into(),
        );
    }
    if !allowed {
        return Err("--execute also needs --allow-ram-gate-write: the run writes configuration RAM byte 0xF7 (RAM only, cleared by removing the battery)".into());
    }
    if std::env::var_os("FUJIMOD_USB_PROXY_URL").is_some() {
        return Err(
            "Unset FUJIMOD_USB_PROXY_URL: this tool reads a camera on this computer".into(),
        );
    }
    // Validate every plan before any device is opened.
    let plans = wanted
        .iter()
        .map(|e| {
            facts
                .with_ram(Region {
                    address: e.address,
                    size: e.size,
                })
                .validate()
        })
        .collect::<Result<Vec<_>, _>>()?;

    let devices = connection::discover(DeviceFilter::Diagnostic).await?;
    let [device] = devices.as_slice() else {
        return Err(format!(
            "Expected exactly one camera in service mode (04cb:ff80); found {}",
            devices.len()
        )
        .into());
    };
    let interfaces = connection::interfaces(device).await?;
    let [interface] = interfaces.as_slice() else {
        return Err("Expected one service interface".into());
    };
    let ids = UsbIds {
        vendor_id: device.vendor_id(),
        product_id: device.product_id(),
    };
    println!(
        "To leave service mode, remove the battery. Never use the OFF switch: shutting down in \
         service mode can factory-reset the camera."
    );
    let output = PathBuf::from(output);
    fs::create_dir(&output)?;
    let connection = Connection::open(
        device,
        *interface,
        TransferOptions {
            timeout: Duration::from_secs(10),
            max_reply_bytes: NonZeroU32::new(1 << 20).unwrap(),
        },
    )
    .await?;
    connection.set_tool("Service memory capture".into());
    let mut session = connection.begin_session(None).await?;
    let mut manifest: Vec<Done> = Vec::new();
    let outcome = async {
        for (extent, plan) in wanted.iter().zip(plans) {
            let started = Instant::now();
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(output.join(format!("{}.partial", extent.name)))?;
            let mut digest = Sha256::new();
            let mut reader = plan.prepare(&mut session, &ids).await?;
            let mut shown = 0;
            while let Some(chunk) = reader.next_chunk().await? {
                file.write_all(&chunk)?;
                digest.update(&chunk);
                let done = reader.bytes_completed();
                if done - shown >= 256 << 10 || done == extent.size {
                    println!("{} {done}/{} bytes", extent.name, extent.size);
                    shown = done;
                }
            }
            if reader.bytes_completed() != extent.size {
                return Err::<(), Failure>(format!("{} ended short", extent.name).into());
            }
            file.sync_all()?;
            fs::rename(
                output.join(format!("{}.partial", extent.name)),
                output.join(format!("{}.bin", extent.name)),
            )?;
            manifest.push(Done {
                name: extent.name.clone(),
                address: extent.address,
                size: extent.size,
                sha256: format!("{:x}", digest.finalize()),
                seconds: started.elapsed().as_secs_f64(),
            });
            fs::write(
                output.join("manifest.json"),
                serde_json::to_string_pretty(&manifest)?,
            )?;
        }
        Ok(())
    }
    .await;
    println!(
        "Remove the battery, disconnect USB, then reinsert the battery before normal startup."
    );
    outcome
}

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use chillmic_core::{devices, Denoiser, Pipeline, PipelineConfig, SAMPLE_RATE};

#[derive(Parser)]
#[command(version, about = "Offline AI noise suppression for your microphone")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List audio devices.
    List,
    /// Clean the microphone live and send it to a virtual cable.
    Run {
        /// Microphone name (substring). Default: system microphone.
        #[arg(short, long)]
        input: Option<String>,
        /// Output device name (substring). Default: first virtual cable found.
        #[arg(short, long)]
        output: Option<String>,
        /// Max noise reduction in dB (lower keeps more ambience). Default: unlimited.
        #[arg(short, long)]
        atten: Option<f32>,
        /// Max output buffer in ms before trimming (latency cap).
        #[arg(long, default_value_t = 120)]
        max_buffer_ms: u32,
    },
    /// Denoise a 48 kHz WAV file (mono or first channel).
    File {
        input: PathBuf,
        output: PathBuf,
        #[arg(short, long)]
        atten: Option<f32>,
    },
    /// Measure CPU cost on synthetic audio, no devices needed.
    Bench {
        #[arg(short, long, default_value_t = 10)]
        seconds: u32,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::List => list(),
        Cmd::Run { input, output, atten, max_buffer_ms } => {
            run(input.as_deref(), output.as_deref(), atten, max_buffer_ms)
        }
        Cmd::File { input, output, atten } => file(&input, &output, atten),
        Cmd::Bench { seconds } => bench(seconds),
    }
}

fn list() -> Result<()> {
    let host = chillmic_core::cpal::default_host();
    let l = devices::list(&host)?;
    let mark = |name: &str, default: &Option<String>| {
        let mut tags = Vec::new();
        if default.as_deref() == Some(name) {
            tags.push("default");
        }
        if devices::is_virtual_cable(name) {
            tags.push("virtual");
        }
        if tags.is_empty() { String::new() } else { format!("  [{}]", tags.join(", ")) }
    };
    println!("Microphones:");
    for n in &l.inputs {
        println!("  {n}{}", mark(n, &l.default_input));
    }
    println!("Outputs:");
    for n in &l.outputs {
        println!("  {n}{}", mark(n, &l.default_output));
    }
    Ok(())
}

fn run(input: Option<&str>, output: Option<&str>, atten: Option<f32>, max_buffer_ms: u32) -> Result<()> {
    let host = chillmic_core::cpal::default_host();
    let input = devices::find_input(&host, input)?;
    let output = devices::find_output(&host, output)?;
    println!("mic    : {}", devices::name(&input));
    println!("output : {}", devices::name(&output));
    println!("loading DeepFilterNet3...");

    let p = Pipeline::start(PipelineConfig { input, output, atten_lim_db: atten, max_buffer_ms })?;
    println!(
        "running (mic {} Hz, model delay {:.0} ms). Ctrl+C to stop.",
        p.input_rate, p.delay_ms
    );

    let s = &p.stats;
    let mut last = (Instant::now(), 0u64, 0u64);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = Instant::now();
        let frames = s.frames.load(Relaxed);
        let busy = s.busy_ns.load(Relaxed);
        let wall = now.duration_since(last.0).as_nanos() as f64;
        let load = (busy - last.2) as f64 / wall * 100.0;
        println!(
            "frames {:>7} | dsp {:>4.1}% of 1 core | snr {:>5.1} dB | underrun {} | overflow {} | trimmed {}",
            frames,
            load,
            s.lsnr_mdb.load(Relaxed) as f32 / 1000.0,
            s.output_underruns.load(Relaxed),
            s.input_overflows.load(Relaxed),
            s.trimmed_samples.load(Relaxed),
        );
        last = (now, frames, busy);
    }
}

fn file(input: &PathBuf, output: &PathBuf, atten: Option<f32>) -> Result<()> {
    let mut reader = hound::WavReader::open(input)?;
    let spec = reader.spec();
    if spec.sample_rate != SAMPLE_RATE {
        bail!("need {SAMPLE_RATE} Hz WAV, got {} Hz", spec.sample_rate);
    }
    let ch = spec.channels as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    let mono: Vec<f32> = samples.chunks(ch).map(|f| f[0]).collect();

    let mut d = Denoiser::new(atten)?;
    let hop = d.hop_size();
    let mut out = vec![0.0f32; mono.len() / hop * hop];
    let t = Instant::now();
    for (i, o) in mono.chunks_exact(hop).zip(out.chunks_exact_mut(hop)) {
        d.process_frame(i, o)?;
    }
    let took = t.elapsed();

    let mut w = hound::WavWriter::create(
        output,
        hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )?;
    // Compensate the model delay so output lines up with input.
    for &s in out.iter().skip(d.delay_samples()) {
        w.write_sample(s)?;
    }
    w.finalize()?;
    let audio = mono.len() as f64 / SAMPLE_RATE as f64;
    println!(
        "{audio:.1}s audio in {:.2}s (RTF {:.3}) -> {}",
        took.as_secs_f64(),
        took.as_secs_f64() / audio,
        output.display()
    );
    Ok(())
}

fn bench(seconds: u32) -> Result<()> {
    let t0 = Instant::now();
    let mut d = Denoiser::new(None)?;
    println!("model load {:.0} ms, delay {:.0} ms", t0.elapsed().as_secs_f64() * 1e3,
        d.delay_samples() as f64 * 1e3 / SAMPLE_RATE as f64);
    let hop = d.hop_size();
    let frames = (SAMPLE_RATE * seconds) as usize / hop;

    // Tone bursts in white noise (xorshift, deterministic).
    let mut rng = 0x2545F4914F6CDD1Du64;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng as f32 / u64::MAX as f32 - 0.5) * 0.1
    };
    let mut input = vec![0.0f32; hop];
    let mut output = vec![0.0f32; hop];
    let mut worst = Duration::ZERO;
    let t = Instant::now();
    for f in 0..frames {
        for (i, s) in input.iter_mut().enumerate() {
            let n = (f * hop + i) as f32;
            let tone = if (f / 50) % 2 == 0 { (n * 220.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.3 } else { 0.0 };
            *s = tone + noise();
        }
        let ft = Instant::now();
        d.process_frame(&input, &mut output)?;
        worst = worst.max(ft.elapsed());
    }
    let took = t.elapsed().as_secs_f64();
    println!(
        "{seconds}s audio in {took:.2}s | RTF {:.3} | avg {:.2} ms/frame | worst {:.2} ms (budget {:.0} ms)",
        took / seconds as f64,
        took * 1e3 / frames as f64,
        worst.as_secs_f64() * 1e3,
        hop as f64 * 1e3 / SAMPLE_RATE as f64
    );
    Ok(())
}

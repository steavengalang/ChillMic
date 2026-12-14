# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

Native desktop app (Rust + egui). Windows first; Linux and macOS planned. One
visual identity across OSes; tray and autostart follow each OS's conventions.

## Users

Anyone who joins calls from a computer: remote workers, students in online
classes, people in Zoom / Google Meet / Teams / Discord. They are not audio
people. They want their voice clean with one click and then to forget the app
exists while it sits in the tray.

## Product Purpose

ChillMic removes background noise (fans, keyboards, traffic, kids, cafés) from
the microphone in real time, fully offline, and hands the clean voice to any
call app through a virtual cable. Success: the user turns it on once, picks it
in their call app, and never thinks about it again.

## Positioning

Open-source, offline, free alternative to Krisp and NVIDIA Broadcast. No
account, no cloud, no minute limits, no GPU requirement. Runs DeepFilterNet3 on
the CPU.

## Operating Context

- Used right before or during a call; often opened, switched on, then hidden.
- Lives in the system tray; can start with the OS.
- Requires a virtual cable on Windows today (VB-CABLE). The call app must be
  pointed at the cable's recording side ("CABLE Output"). This step confuses
  non-technical users and must be guided.

## Capabilities and Constraints

- Live noise suppression at 48 kHz, 10 ms frames, ~30 ms model delay.
- Adjustable reduction strength (6 dB .. Max), bypass for A/B comparison.
- Input and output level metering, CPU load readout.
- UI languages: English and Bahasa Indonesia, switchable.
- Not yet: own virtual mic driver, speaker-side cleanup, Linux/macOS backends.

## Brand Commitments

- Name: ChillMic. Tone: calm, plain, confident. No hype.
- License: MIT OR Apache-2.0.

## Evidence on Hand

No benchmarks, users, or testimonials yet. Do not invent any.

## Product Principles

1. One click to clean voice; everything else is optional.
2. Always show that it is working (live meters, clear ON state).
3. Guide the virtual-cable setup instead of assuming knowledge.
4. Stay out of the way: tray, autostart, low CPU.
5. Offline and private by default, stated plainly.

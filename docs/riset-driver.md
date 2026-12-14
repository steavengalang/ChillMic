# Riset: virtual mic + noise suppression (Desember 2026)

Tujuan: app open-source, offline, cross-platform yang membersihkan suara mic
(pengganti Krisp / NVIDIA Broadcast) dan muncul sebagai mic baru di Zoom, Meet,
Discord, OBS, dsb.

## Ringkasan keputusan

| Platform | Cara jadi "mic" | Sulit? | Status v0 |
|---|---|---|---|
| Windows | App user-mode → kabel virtual (VB-CABLE / driver sendiri) | Driver = sulit (signing) | v0 pakai kabel yang sudah terpasang |
| Windows (v2) | APO di pipeline mic asli (cara Equalizer APO) | Sedang, berisiko | Riset lanjut |
| Linux | PipeWire virtual source | Mudah | Belum |
| macOS | AudioServerPlugIn (HAL plugin user-space, seperti BlackHole) | Sedang | Belum |

Mesin DSP: **DeepFilterNet3** (Rust, `libDF` + tract), sama di semua platform.

## 1. Windows: kenapa driver itu masalah utama

Virtual mic di Windows = driver audio kernel-mode (PortCls/WaveRT, turunan
sampel SysVAD Microsoft). Sejak Windows 10 1607, driver kernel baru **harus
ditandatangani Microsoft**:

- Jalur: *attestation signing* lewat Partner Center (Hardware Dev Center).
- Syarat: akun Partner Center + **sertifikat EV** terdaftar di akun.
  EV biasanya untuk badan usaha, biaya ratusan USD per tahun (cek vendor:
  Certum, DigiCert, GlobalSign, IdenTrust, Sectigo, SSL.com).
- Attestation tidak bisa didistribusikan lewat Windows Update ritel (butuh WHCP/HLK),
  tapi cukup untuk installer sendiri.
- Tanpa itu, user harus menyalakan *test signing mode* → tidak layak untuk user awam.

Sertifikat Authenticode biasa (termasuk SignPath Foundation yang gratis untuk OSS)
cukup untuk exe/installer dan driver **user-mode**, tapi menurut aturan di atas
tidak cukup untuk driver audio kernel. Perlu diverifikasi langsung sebelum
memutuskan.

### Proyek driver open-source yang ada

- **VirtualDrivers/Virtual-Audio-Driver**: MIT (kode SysVAD: MS-PL), ~446 star.
  Speaker + mic virtual Win10/11. Rilis "Signed 25.7.14" via SignPath, tapi README
  masih bilang butuh test signing. Mekanisme isi audio ke mic tidak dijelaskan;
  shared memory ditawarkan sebagai build berbayar.
- **lien030/Virtual-Audio-Driver**: fork di atas + API injeksi PCM + Rust SDK
  (`lien030/virtual-mic-client`). Masih test-signed, 0 star. Paling cocok
  dijadikan basis driver sendiri.
- **Nactro-Development/DeckX-Virtual-Audio-Driver**: MIT, pipeline CI + SignPath.
- **NezucloudResearch/acxmic**: KMDF + ACX (model baru), belum ditandatangani.
- **Audbol/Windows-virtual-audio-processor**: turunan SimpleAudioSample, README
  menjelaskan jalur attestation.

Kesimpulan: kode driver sudah tersedia (MIT). Hambatannya murni **signing**
(biaya + badan usaha), bukan teknis.

### VB-CABLE

Donationware, sudah ditandatangani, dipakai jutaan orang. Syarat redistribusi /
bundling di installer belum ditemukan → **jangan dibundel**, minta user
memasangnya sendiri (atau pakai kabel virtual lain). App mendeteksi otomatis.

### Alternatif: APO (Audio Processing Object)

- APO = DLL COM yang dimuat `audiodg.exe`, bisa dipasang ke endpoint mic asli
  (capture SFX/MFX). Ini cara kerja Equalizer APO: berlaku untuk semua app tanpa
  perangkat baru.
- Plus: tidak butuh driver kernel, user tidak perlu ganti mic di Zoom.
- Minus: crash = audio sistem mati; konfigurasi hilang saat driver audio
  di-update; aturan signing APO dan "protected audio" belum terverifikasi;
  mode RAW capture melewati APO.
- Kandidat v2 setelah v0 terbukti.

## 2. Linux

PipeWire: buat virtual source (filter-chain / node sendiri via `pipewire-rs`).
Tanpa driver, tanpa signing. NoiseTorch (Go, cuma PulseAudio, sudah tidak aktif)
membuktikan permintaannya.

## 3. macOS

AudioServerPlugIn (HAL plugin) berjalan di user-space, tidak perlu kext.
Contoh: BlackHole (GPLv3, jangan salin kodenya jika ingin MIT). Perlu code sign +
notarization (akun Apple Developer, $99/tahun).

## 4. Mesin DSP: DeepFilterNet3

- Repo `Rikorose/DeepFilterNet`, crate `deep_filter` (lib `df`), MIT/Apache-2.0.
- Versi di crates.io (0.2.5) tua dan **tidak punya fitur `tract`** → pakai git
  dependency dengan fitur `tract` + `default-model` (model DFN3 tertanam).
- API: `DfTract::new(DfParams::default(), &RuntimeParams::default_with_ch(1))`,
  `process(noisy: ArrayView2<f32>, enh: ArrayViewMut2<f32>) -> lsnr`.
  Input `[channel, hop_size]`, 48 kHz, hop 480 sampel (10 ms).
- `set_atten_lim(db)` untuk mengatur seberapa agresif.
- Paper: RTF 0.19 single-thread di i5-8250U → ringan untuk CPU biasa.
  Latensi algoritmik sekitar 40 ms (perlu diukur sendiri).
- Ada juga model low-latency (`default-model-ll`).

## 5. Rencana tahap

1. **v0 (repo ini)**: CLI. Mic asli → DeepFilterNet → output ke kabel virtual.
   Ukur CPU dan latensi.
2. **v1**: GUI tray (on/off, level), auto-detect kabel, auto-start,
   juga membersihkan suara lawan bicara (output → speaker).
3. **v2 Windows**: pilih antara driver sendiri (fork lien030 + attestation)
   atau APO.
4. **Linux** (PipeWire) dan **macOS** (HAL plugin).

## Sumber

- https://github.com/VirtualDrivers/Virtual-Audio-Driver
- https://github.com/lien030/Virtual-Audio-Driver
- https://github.com/Nactro-Development/DeckX-Virtual-Audio-Driver
- https://github.com/NezucloudResearch/acxmic
- https://github.com/Audbol/Windows-virtual-audio-processor
- https://learn.microsoft.com/windows-hardware/drivers/dashboard/code-signing-attestation
- https://learn.microsoft.com/windows-hardware/drivers/dashboard/code-signing-reqs
- https://learn.microsoft.com/windows-hardware/drivers/audio/windows-11-apis-for-audio-processing-objects
- https://github.com/dechamps/apo
- https://github.com/Rikorose/DeepFilterNet
- https://arxiv.org/pdf/2305.08227.pdf

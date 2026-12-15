# Phone Monitor — HP jadi monitor kedua (Rust)

PC ──H.264──▶ HP. Kabel USB dan Wi-Fi memakai protokol yang sama; HP mencoba kabel dulu, lalu Wi-Fi.

## Pemakaian (3 langkah)
1. **PC**: jalankan `PhoneMonitor-Setup.exe` → terpasang + shortcut + langsung jalan.
   Pertama kali, ia mengunduh ffmpeg & adb sendiri (±90 MB, sekali saja).
   Windows SmartScreen mungkin memperingatkan (aplikasi belum bertanda tangan digital):
   klik **More info → Run anyway**. Izinkan Windows Firewall bila diminta.
2. **HP**: pasang `PhoneMonitor.apk` (izinkan "pasang dari sumber tidak dikenal").
3. Buka aplikasi di HP. Kabel: aktifkan *USB debugging* dan izinkan komputer. Wi-Fi: satu jaringan (5 GHz).

## Mendapatkan APK (otomatis, gratis, tanpa memasang Android Studio)
APK dibangun oleh GitHub Actions memakai `.github/workflows/build.yml`:
1. Buat repository GitHub (boleh Private) → *Add file → Upload files* → seret **seluruh isi** folder ini
   (termasuk folder `.github`).
2. Tab **Actions → build → Run workflow**. Tunggu ±10–15 menit.
3. Buka run yang selesai → bagian **Artifacts** → unduh `PhoneMonitor-Android` (isinya APK)
   dan `PhoneMonitor-Windows` (versi installer .exe yang dibangun di Windows).
   Membuat Release dengan tag `v1` otomatis melampirkan keduanya.
Catatan: kunci penanda tangan dibuat baru tiap build, jadi saat memperbarui, hapus dulu aplikasi lama di HP.

## Opsi lanjutan (jalankan lewat terminal)
    PhoneMonitor.exe --mode wired|wireless|auto --encoder auto|h264_nvenc|h264_amf|h264_qsv|libx264
                     --fps 60 --mbps 15 --size 1920x1080 --display 0
Tanpa argumen (klik dua kali) → menu pilihan mode.

## Cara kerja
Layar PC → ffmpeg (capture DXGI + encoder GPU, tanpa B-frame) → host Rust (potong per-frame, buang frame
bila jaringan tertinggal, lanjut di keyframe) → TCP_NODELAY → HP: MediaCodec hardware → Surface langsung.
Kabel = `adb reverse tcp:7000`; Wi-Fi = beacon UDP :7001.

## Membangun sendiri
    cargo build --release -p host                      # PC (butuh Rust)
    cargo install cargo-apk && cd client && cargo apk build --release   # HP (butuh Android SDK/NDK + keystore)

## Batasan
- Mirror layar; untuk monitor "extended" pasang virtual display (mis. Virtual Display Driver) lalu `--display N`.
- Wi-Fi tidak terenkripsi/terotentikasi → hanya di jaringan tepercaya. Mode kabel hanya localhost.
- Belum ada input sentuh, audio, dan dukungan macOS.

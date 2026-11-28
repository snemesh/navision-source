// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The summary's conclusions, from the [`Facts`] alone: each rule says
//! what was read (a fact) apart from what it points to (likely), with the
//! lines it rests on. Nothing here proves a cause that the facts do not
//! show; and no finding is never «everything works» — the summary says
//! what was not checked beside it.

use crate::facts::{Card, Facts};
use crate::model::{Area, Finding, Kind};

/// Memory available below this share of the whole is short.
const MEM_LOW: f64 = 0.10;
/// Pressure stall (percent of the last minute) that a person feels as lag.
const PSI_SOME: f32 = 20.0;
const PSI_FULL: f32 = 5.0;
/// A filesystem with less than this left, or this share, is about full.
const SPACE_BYTES: u64 = 2 << 30;
const SPACE_SHARE: f64 = 0.05;
/// The processor's heat at which it slows itself.
const HOT: f32 = 90.0;
/// NVIDIA's driver versions NovaOS's path needs: GBM (the compositor draws
/// through it) since 495, explicit sync since 555, fences in KMS (a flip
/// waits for the GPU itself) since 560.35.03.
pub const NVIDIA_GBM: &[u32] = &[495];
pub const NVIDIA_SYNC: &[u32] = &[555];
pub const NVIDIA_KMS_FENCE: &[u32] = &[560, 35, 3];

/// An NVIDIA driver older than NovaOS's whole path wants.
pub fn nvidia_old(v: &[u32]) -> bool {
    v < NVIDIA_KMS_FENCE
}

/// `[580, 95, 5]` as NVIDIA writes it, `580.95.05`.
pub fn version_words(v: &[u32]) -> String {
    v.iter().enumerate().map(|(i, n)| if i == 2 { format!("{n:02}") } else { n.to_string() }).collect::<Vec<_>>().join(".")
}

/// Every rule, in the order of the summary: graphics first (what lag on a
/// desktop most often is), then resources, disks, hardware, NovaOS.
pub fn findings(f: &Facts) -> Vec<Finding> {
    let mut out = Vec::new();
    for rule in [graphics, nvidia, nvidia_setup, sync, memory, processor, disks, hardware, nova, system] {
        rule(f, &mut out);
    }
    out.sort_by_key(|x| x.kind);
    out
}

fn graphics(f: &Facts, out: &mut Vec<Finding>) {
    if let Some(d) = f.drawing.as_ref().filter(|d| d.software()) {
        out.push(
            Finding::new(Kind::Fact, Area::Driver, "NovaOS рисует процессором (программная отрисовка): ускорения графики нет")
                .advice("Нужен драйвер видеокарты: см. пункты ниже о драйвере")
                .evidence(&d.line),
        );
    }
    let firmware = ["simpledrm", "efidrm", "vesadrm", "ofdrm"];
    for c in &f.cards {
        if let Some(drv) = c.driver.as_deref().filter(|d| firmware.contains(d)) {
            out.push(Finding::new(Kind::Fact, Area::Driver,
                format!("Экран ведёт прошивочный драйвер {drv}: драйвер видеокарты не загружен")).evidence(&c.model));
        }
    }
    let nvidia_owns = f.cards.iter().any(|c| c.nvidia() && c.driver.as_deref() != Some("nvidia"));
    if f.drawing.as_ref().is_some_and(|d| d.software()) && f.cards.iter().any(|c| c.mesa()) && !nvidia_owns {
        out.push(Finding::new(Kind::Likely, Area::Driver, "Карта Intel или AMD без своего драйвера: её ведёт Mesa, а рисует процессор").advice(
            "Проверьте: lspci -k (у карты должен быть драйвер i915, xe или amdgpu), нет ли nomodeset в параметрах ядра, \
             стоят ли libgl1-mesa-dri, libegl-mesa0 и libgbm1 (sudo apt install …); карта новее ядра — обновите ядро (linux-generic-hwe)",
        ));
    }
    if !f.mesa_missing.is_empty() {
        out.push(Finding::new(Kind::Fact, Area::Driver, format!("Нет пакетов Mesa для карты Intel или AMD: {}", f.mesa_missing.join(", ")))
            .advice(format!("sudo apt install {}", f.mesa_missing.join(" "))));
    }
    if f.cards.iter().any(Card::nvidia) && f.cards.iter().any(Card::mesa) {
        let on = f.drawing.as_ref().map_or_else(|| "одной из них".to_string(), |d| format!("той, что ведёт {}", d.driver));
        out.push(Finding::new(Kind::Note, Area::Driver, format!("Две видеокарты (встроенная и NVIDIA): NovaOS рисует на {on}"))
            .advice("Программы на NVIDIA запускаются через PRIME (prime-run или __NV_PRIME_RENDER_OFFLOAD=1); NovaOS пока открывает одну карту"));
    }
    if f.nomodeset {
        out.push(
            Finding::new(Kind::Fact, Area::System, "Ядро запущено с nomodeset: драйверы видеокарт не включают экран")
                .advice("Уберите nomodeset из GRUB_CMDLINE_LINUX_DEFAULT в /etc/default/grub, затем sudo update-grub и перезагрузка"),
        );
    }
    if let Some(vm) = &f.virtual_machine {
        out.push(Finding::new(Kind::Note, Area::System, format!("Это виртуальная машина ({vm}): графику и нагрев видит только хост")));
    }
}

fn nvidia(f: &Facts, out: &mut Vec<Finding>) {
    let Some(card) = f.cards.iter().find(|c| c.nvidia()) else { return };
    let model = card.model.clone();
    match card.driver.as_deref() {
        Some("nouveau") => out.push(
            Finding::new(Kind::Fact, Area::Driver, "Видеокарта NVIDIA работает на свободном драйвере nouveau")
                .advice(
                    "Карты до RTX 20 (GTX 10xx и старше) под nouveau остаются на стартовых частотах: \
                     поставьте драйвер NVIDIA (sudo ubuntu-drivers install, для GTX 10xx — nvidia-driver-580) и перезагрузитесь",
                )
                .evidence(model),
        ),
        Some("nvidia") => {
            if f.nvidia_modeset == Some(false) {
                out.push(
                    Finding::new(Kind::Fact, Area::Driver,
                        "Драйвер NVIDIA загружен без nvidia-drm.modeset=1: Wayland-сеанс не может вывести изображение через него")
                        .advice("Добавьте nvidia-drm.modeset=1 в параметры ядра (или options nvidia-drm modeset=1 в /etc/modprobe.d) и перезагрузитесь"),
                );
            }
        }
        _ => {
            let mut why = Finding::new(Kind::Fact, Area::Driver, "Драйвер видеокарты NVIDIA не загружен").evidence(model);
            let mut likely = Vec::new();
            match &f.nvidia_packages {
                Some(p) if p.is_empty() => likely.push("пакет драйвера NVIDIA не установлен (sudo ubuntu-drivers install)".to_string()),
                Some(p) => why = why.evidence(format!("установлено: {}", p.join(", "))),
                None => {}
            }
            if f.nvidia_module_built == Some(false) && f.nvidia_packages.as_ref().is_some_and(|p| !p.is_empty()) {
                likely.push(
                    "пакет есть, но модуль не собран для работающего ядра \
                     (DKMS не собрал его после обновления ядра: sudo dkms autoinstall или переустановка пакета)"
                        .into(),
                );
            }
            if f.secure_boot == Some(true) && f.nvidia_module_built != Some(false) {
                likely.push(
                    "включён Secure Boot: неподписанный модуль ядро не загружает (подписать ключом MOK при установке или выключить Secure Boot)".into(),
                );
            }
            if !f.kernel.nvidia_load.is_empty() {
                likely.push("ядро отказало модулю при загрузке (строки ниже)".into());
                for l in f.kernel.nvidia_load.iter().take(3) {
                    why = why.evidence(l.clone());
                }
            }
            if f.nouveau_blacklisted && card.driver.is_none() {
                likely.push("nouveau в чёрном списке, а nvidia не загрузился: карта осталась вовсе без драйвера".into());
            }
            out.push(why.advice("Проверить: nvidia-smi, lsmod | grep nvidia, mokutil --sb-state"));
            for l in likely {
                out.push(Finding::new(Kind::Likely, Area::Driver, l));
            }
        }
    }
}

/// What NovaOS needs of a working NVIDIA driver: a version new enough,
/// the EGL platform for Wayland, sleep that keeps video memory.
fn nvidia_setup(f: &Facts, out: &mut Vec<Finding>) {
    if let Some(v) = f.nvidia_version.as_deref().filter(|v| nvidia_old(v)) {
        let words = version_words(v);
        let why = if v < NVIDIA_GBM {
            format!("Драйвер NVIDIA {words} старше 495: в нём нет GBM, и NovaOS не может рисовать через него")
        } else if v < NVIDIA_SYNC {
            format!("Драйвер NVIDIA {words} старше 555: без explicit sync и fence в KMS окна могут дёргаться и рваться")
        } else {
            format!("Драйвер NVIDIA {words} старше 560.35.03: без fence в KMS кадр ждёт видеокарту дольше")
        };
        let advice = match &f.nvidia_offered {
            Some(d) => format!("Ubuntu предлагает {d}: sudo ubuntu-drivers install {d} и перезагрузка"),
            None => "Более новый драйвер Ubuntu не предлагает (ubuntu-drivers list): для этой карты он может быть последним".into(),
        };
        out.push(Finding::new(Kind::Fact, Area::Driver, why).advice(advice));
    }
    if f.nvidia_egl_wayland == Some(false) {
        out.push(Finding::new(Kind::Fact, Area::Driver, "Нет libnvidia-egl-wayland1: программы под Wayland на драйвере NVIDIA рисуют процессором")
            .advice("sudo apt install libnvidia-egl-wayland1"));
    }
    if f.nvidia_sleep == Some(false) {
        out.push(Finding::new(Kind::Fact, Area::Driver, "Сон с драйвером NVIDIA не настроен: после сна окна могут потерять изображение").advice(
            "sudo systemctl enable nvidia-suspend nvidia-resume nvidia-hibernate и options nvidia NVreg_PreserveVideoMemoryAllocations=1 \
             NVreg_TemporaryFilePath=/var в /etc/modprobe.d, затем перезагрузка",
        ));
    }
}

fn sync(f: &Facts, out: &mut Vec<Finding>) {
    let card = f.cards.iter().any(|c| c.nvidia() && c.driver.as_deref() == Some("nvidia"));
    let proprietary = card || f.drawing.as_ref().is_some_and(|d| d.driver.starts_with("nvidia"));
    if proprietary && f.explicit_sync == Some(false) {
        out.push(
            Finding::new(Kind::Likely, Area::NovaOS,
                "Драйвер NVIDIA без explicit sync: эта версия NovaOS его ещё не поддерживает, окна могут не обновляться до изменения размера")
                .advice("Известное ограничение NovaOS; пришлите отчёт разработчикам"),
        );
    }
}

fn memory(f: &Facts, out: &mut Vec<Finding>) {
    if f.mem_total > 0 && (f.mem_available as f64) < f.mem_total as f64 * MEM_LOW {
        let mut x = Finding::new(Kind::Fact, Area::Resources, format!("Мало свободной памяти: доступно {} из {}", nova_words::memory(f.mem_available),
            nova_words::memory(f.mem_total)));
        if f.swap_total > 0 {
            x = x.evidence(format!("подкачка занята {} из {}", nova_words::memory(f.swap_used), nova_words::memory(f.swap_total)));
        }
        out.push(x.advice("Закройте тяжёлые программы; если так всегда — памяти не хватает для этой работы"));
    }
    if let Some(p) = f.mem_pressure.filter(|p| p.some60 >= PSI_SOME || p.full60 >= PSI_FULL) {
        out.push(Finding::new(Kind::Fact, Area::Resources, format!("Программы ждали память {:.0} % последней минуты (все разом — {:.0} %)", p.some60,
            p.full60)));
    }
    if !f.kernel.oom.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::Resources, format!("С загрузки память кончалась: система завершала программы ({} раз)", f.kernel.oom.len()));
        for l in f.kernel.oom.iter().rev().take(3) {
            x = x.evidence(l.clone());
        }
        out.push(x);
    }
}

fn processor(f: &Facts, out: &mut Vec<Finding>) {
    let busy = f.cpu_pressure.is_some_and(|p| p.some60 >= 50.0) || f.load1.is_some_and(|l| l > f.threads.max(1) as f32 * 1.5);
    if busy {
        let mut x = Finding::new(Kind::Fact, Area::Resources, "Процессор перегружен: задачи ждут своей очереди");
        if let Some(p) = f.cpu_pressure {
            x = x.evidence(format!("ожидание процессора {:.0} % последней минуты", p.some60));
        }
        for (name, cpu) in f.busiest.iter().take(3) {
            x = x.evidence(format!("{name}: {:.0} % процессора", cpu * 100.0));
        }
        out.push(x);
    }
    if f.cpu_celsius.is_some_and(|t| t >= HOT) || !f.kernel.thermal.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::Hardware, "Процессор перегревается и сбрасывает частоту");
        if let Some(t) = f.cpu_celsius {
            x = x.evidence(format!("{t:.0} °C сейчас"));
        }
        out.push(x.advice("Проверьте охлаждение: пыль, вентиляторы, термопасту"));
    }
}

fn disks(f: &Facts, out: &mut Vec<Finding>) {
    for s in &f.spaces {
        // A small partition (`/boot`) is judged by its share alone.
        let low = (s.free as f64) < s.total as f64 * SPACE_SHARE || (s.total > SPACE_BYTES * 10 && s.free < SPACE_BYTES);
        if s.total > 0 && low {
            out.push(Finding::new(Kind::Fact, Area::Storage, format!("На {} почти нет места: свободно {}", s.mount, nova_words::size(s.free))));
        }
    }
    if let Some(p) = f.io_pressure.filter(|p| p.full60 >= PSI_FULL) {
        out.push(Finding::new(Kind::Fact, Area::Storage, format!("Все задачи разом ждали диск {:.0} % последней минуты", p.full60)));
    }
    for d in f.drives.iter().flatten() {
        if d.failing || !d.warnings.is_empty() || d.bad_sectors.is_some_and(|b| b > 0) {
            out.push(Finding::new(Kind::Fact, Area::Hardware, format!("Диск {} сообщает о неисправности",
                d.name)).advice("Сделайте резервную копию и замените диск"));
        }
    }
    if !f.kernel.disk.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::Storage, format!("Ошибки дисков или файловых систем в журнале ядра ({})", f.kernel.disk.len()));
        for l in f.kernel.disk.iter().rev().take(3) {
            x = x.evidence(l.clone());
        }
        out.push(x);
        out.push(Finding::new(Kind::Likely, Area::Hardware, "Причина ошибок дисков — сам диск, кабель или питание (по журналу одного не отличить от другого)"));
    }
}

/// A kernel line of the GPU hanging or being reset (a missed interrupt,
/// «Fence fallback timer expired», is not one).
fn gpu_hang(l: &str) -> bool {
    ["Xid", "fallen off the bus", "GPU reset", "gpu reset", "ring reset", "GPU hang", "gpu hang",
        "flip_done timed out"].iter().any(|w| l.contains(w)) || (l.contains("ring") && l.contains("timeout"))
}

fn hardware(f: &Facts, out: &mut Vec<Finding>) {
    if !f.kernel.gpu.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::Driver, format!("Предупреждения и ошибки графики в журнале ядра ({})", f.kernel.gpu.len()));
        for l in f.kernel.gpu.iter().rev().take(2) {
            x = x.evidence(l.clone());
        }
        let hangs: Vec<&String> = f.kernel.gpu.iter().filter(|l| gpu_hang(l)).collect();
        if let Some(last) = hangs.last() {
            x = x.evidence(format!("{} строк о зависании или сбросе, последняя: {last}", hangs.len()));
        }
        out.push(x);
        if !hangs.is_empty() {
            out.push(Finding::new(Kind::Likely, Area::Driver,
                "Видеокарта зависала или сбрасывалась: драйвер, питание или перегрев карты (по журналу причина не доказана)"));
        }
    }
    if !f.kernel.hardware.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::Hardware, format!("Ядро сообщило об ошибках оборудования или прошивки ({})", f.kernel.hardware.len()));
        for l in f.kernel.hardware.iter().rev().take(3) {
            x = x.evidence(l.clone());
        }
        out.push(x);
    }
}

fn nova(f: &Facts, out: &mut Vec<Finding>) {
    if !f.nova_panics.is_empty() {
        let mut x = Finding::new(Kind::Fact, Area::NovaOS, format!("Программы NovaOS падали ({} раз в журналах)", f.nova_panics.len()));
        for l in f.nova_panics.iter().rev().take(2) {
            x = x.evidence(l.clone());
        }
        out.push(x.advice("Это ошибка NovaOS: пришлите отчёт разработчикам"));
    }
}

fn system(f: &Facts, out: &mut Vec<Finding>) {
    if !f.failed_units.is_empty() {
        out.push(Finding::new(Kind::Note, Area::System, format!("Не запустились службы: {}", f.failed_units.join(", "))));
    }
    if !f.crashes.is_empty() {
        out.push(Finding::new(Kind::Note, Area::System, format!("Аварийно завершались программы за неделю: {}", f.crashes.len())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::{Card, Drawing, Pressure};

    fn gtx(driver: Option<&str>) -> Card {
        Card { name: "01:00.0".into(), vendor: "0x10de".into(), device: "0x1b81".into(), model: "NVIDIA GP104 [GeForce GTX 1070]".into(),
            driver: driver.map(Into::into), boot_vga: true }
    }

    fn titles(f: &Facts) -> Vec<(Kind, String)> {
        findings(f).into_iter().map(|x| (x.kind, x.title)).collect()
    }

    #[test]
    fn a_gtx_without_its_driver_under_secure_boot() {
        let f = Facts {
            cards: vec![gtx(None)],
            nvidia_packages: Some(vec!["nvidia-driver-580 580.95".into()]),
            nvidia_module_built: Some(true),
            secure_boot: Some(true),
            drawing: Some(Drawing { driver: "simpledrm".into(), renderer: "llvmpipe (LLVM 20)".into(), ..Default::default() }),
            ..Default::default()
        };
        let t = titles(&f);
        assert!(t.iter().any(|(k, s)| *k == Kind::Fact && s.contains("рисует процессором")), "{t:?}");
        assert!(t.iter().any(|(k, s)| *k == Kind::Fact && s.contains("NVIDIA не загружен")));
        assert!(t.iter().any(|(k, s)| *k == Kind::Likely && s.contains("Secure Boot")), "the cause is a guess, not a fact");
        assert!(!t.iter().any(|(_, s)| s.contains("не установлен")), "the package is there");
    }

    #[test]
    fn a_gtx_on_nouveau_and_one_on_nvidia_without_explicit_sync() {
        let t = titles(&Facts { cards: vec![gtx(Some("nouveau"))], ..Default::default() });
        assert!(t.iter().any(|(k, s)| *k == Kind::Fact && s.contains("nouveau")));
        let f = Facts { cards: vec![gtx(Some("nvidia"))], nvidia_modeset: Some(true), explicit_sync: Some(false), ..Default::default() };
        let t = titles(&f);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].0 == Kind::Likely && t[0].1.contains("explicit sync"));
        let unknown = Facts { explicit_sync: None, ..f };
        assert!(titles(&unknown).is_empty(), "not told by the compositor: no guess");
    }

    #[test]
    fn resources_disks_and_hardware() {
        let f = Facts {
            mem_total: 8 << 30,
            mem_available: 300 << 20,
            mem_pressure: Some(Pressure { some60: 40.0, full60: 12.0 }),
            spaces: vec![crate::facts::Space { mount: "/".into(), total: 100 << 30, free: 1 << 30 }],
            kernel: crate::facts::KernelEvents { read: true, disk: vec!["ata3.00: failed command".into()],
                gpu: vec!["NVRM: Xid 79, GPU has fallen off the bus".into()], ..Default::default() },
            ..Default::default()
        };
        let t = titles(&f);
        for want in ["Мало свободной памяти", "ждали память", "почти нет места", "Ошибки дисков", "зависала или сбрасывалась"] {
            assert!(t.iter().any(|(_, s)| s.contains(want)), "{want}: {t:?}");
        }
        assert!(t.windows(2).all(|w| w[0].0 <= w[1].0), "facts before guesses");
        let boot = Facts { spaces: vec![crate::facts::Space { mount: "/boot".into(), total: 2 << 30, free: 1 << 30 }], ..Default::default() };
        assert!(findings(&boot).is_empty(), "half of a small /boot free is no shortage");
        let fence = Facts { kernel: crate::facts::KernelEvents { gpu: vec!["amdgpu: Fence fallback timer expired on ring gfx_0.1.0".into()],
            ..Default::default() }, ..Default::default() };
        assert_eq!(findings(&fence).len(), 1, "a missed interrupt is no hang");
    }

    #[test]
    fn nvidia_needs_its_wayland_egl_sleep_and_a_new_enough_version() {
        let fine = Facts { cards: vec![gtx(Some("nvidia"))], nvidia_modeset: Some(true), nvidia_version: Some(vec![580, 95, 5]),
            nvidia_egl_wayland: Some(true), nvidia_sleep: Some(true), ..Default::default() };
        assert!(titles(&fine).is_empty(), "{:?}", titles(&fine));
        let t = titles(&Facts { nvidia_egl_wayland: Some(false), nvidia_sleep: Some(false), ..fine.clone() });
        assert!(t.iter().any(|(k, s)| *k == Kind::Fact && s.contains("libnvidia-egl-wayland1")), "{t:?}");
        assert!(t.iter().any(|(k, s)| *k == Kind::Fact && s.contains("Сон")), "{t:?}");
        let old = |v: Vec<u32>| findings(&Facts { nvidia_version: Some(v), ..fine.clone() });
        assert!(old(vec![470, 256, 2])[0].title.contains("470.256.02 старше 495"), "{:?}", old(vec![470, 256, 2]));
        assert!(old(vec![550, 1, 2])[0].title.contains("старше 555"));
        assert!(old(vec![560, 28, 3])[0].title.contains("старше 560.35.03"));
        assert!(old(vec![560, 35, 3]).is_empty());
        let offered = findings(&Facts { nvidia_version: Some(vec![535, 1]), nvidia_offered: Some("nvidia-driver-580".into()), ..fine });
        assert!(offered[0].advice.contains("ubuntu-drivers install nvidia-driver-580"), "{offered:?}");
    }

    #[test]
    fn intel_and_amd_on_the_cpu_get_advice_and_a_hybrid_a_note() {
        let intel = Card { vendor: "0x8086".into(), driver: Some("simpledrm".into()), model: "Intel UHD 620".into(), ..Default::default() };
        let cpu = Some(Drawing { driver: "simpledrm".into(), renderer: "llvmpipe".into(), ..Default::default() });
        let f = Facts { cards: vec![intel.clone()], drawing: cpu, mesa_missing: vec!["libegl-mesa0".into()], ..Default::default() };
        let all = findings(&f);
        let advice = all.iter().find(|x| x.title.contains("Intel или AMD без своего драйвера")).expect("advice for Intel");
        assert!(advice.advice.contains("i915") && advice.advice.contains("nomodeset"), "{advice:?}");
        assert!(all.iter().any(|x| x.kind == Kind::Fact && x.advice == "sudo apt install libegl-mesa0"), "{all:?}");
        let laptop = Facts { cards: vec![Card { driver: Some("i915".into()), ..intel }, gtx(Some("nvidia"))], nvidia_modeset: Some(true),
            drawing: Some(Drawing { driver: "i915".into(), renderer: "Mesa Intel(R) UHD".into(), ..Default::default() }), ..Default::default() };
        let t = titles(&laptop);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].0 == Kind::Note && t[0].1.contains("ведёт i915"), "{t:?}");
    }

    #[test]
    fn nothing_read_is_no_finding() {
        assert!(findings(&Facts::default()).is_empty());
    }
}

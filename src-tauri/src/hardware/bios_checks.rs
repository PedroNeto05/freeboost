//! Interpret reported values and provide manual checks for settings Windows cannot confirm.

use super::*;

/// A setting Windows can't read: how to check it, with no state claimed.
fn manual(
    id: &str,
    category: Cat,
    location: FixLocation,
    impact: Impact,
    key: (&str, &str),
    steps: Vec<String>,
) -> HardwareCheck {
    HardwareCheck::new(id, category, t!(key.0), Tip, impact, location)
        .summary(t!(key.1))
        .steps(steps)
}

fn known_part(part: &str) -> Option<&str> {
    let part = part.trim();
    (part.len() >= 5
        && part.bytes().any(|c| c.is_ascii_alphabetic())
        && part.bytes().any(|c| c.is_ascii_digit())
        && !part.to_ascii_lowercase().starts_with("unknown"))
    .then_some(part)
}

fn mixed_memory(modules: &[&MemModule], laptop: bool) -> Option<HardwareCheck> {
    let [first, second, rest @ ..] = modules else {
        return None;
    };
    let mut capacity = None;
    let mut part = None;
    let mut mixed = false;
    let mut complete = true;
    for module in [first, second].into_iter().chain(rest) {
        if module.capacity_mb > 0 {
            mixed |= *capacity.get_or_insert(module.capacity_mb) != module.capacity_mb;
        } else {
            complete = false;
        }
        if let Some(id) = known_part(&module.part_number) {
            mixed |= !part.get_or_insert(id).eq_ignore_ascii_case(id);
        } else {
            complete = false;
        }
    }

    let (status, summary) = if mixed {
        // Laptops often ship with soldered memory that differs from the added stick.
        (if laptop { Tip } else { Improve }, t!("hardware.readings.mixed"))
    } else if complete {
        (Fine, t!("hardware.readings.matchingModules"))
    } else {
        (Unknown, t!("hardware.readings.modulesUnknown"))
    };
    Some(
        HardwareCheck::new(
            "ram-module-match",
            Cat::Memory,
            t!("hardware.readings.modulesTitle"),
            status,
            Low,
            Hardware,
        )
        .summary(summary)
        .steps(vec![tr!("hardware.readings.checkModules")]),
    )
}

fn memory_voltage(modules: &[&MemModule]) -> HardwareCheck {
    let mut values: Vec<u32> = modules
        .iter()
        .map(|m| m.configured_mv)
        .filter(|&mv| mv > 0 && mv < 65535)
        .collect();
    let complete = !modules.is_empty() && values.len() == modules.len();
    values.sort_unstable();
    values.dedup();
    let mut check = HardwareCheck::new(
        "ram-configured-voltage",
        Cat::Memory,
        t!("hardware.readings.voltageTitle"),
        // Shown as information: the value alone doesn't say whether it is right for the kit.
        if complete { Tip } else { Unknown },
        if complete { NO_FPS } else { Low },
        Bios,
    )
    .summary(if complete {
        t!("hardware.readings.voltageReported")
    } else {
        t!("hardware.readings.voltageUnknown")
    })
    .steps(vec![tr!("hardware.readings.voltageManual")]);
    if !values.is_empty() {
        check = check.current(
            values
                .iter()
                .map(|mv| format!("{mv} mV"))
                .collect::<Vec<_>>()
                .join(" / "),
        );
    }
    check
}

fn memory_slots(ctx: &Ctx, modules: &[&MemModule]) -> Option<HardwareCheck> {
    let [first, second] = modules else { return None };
    if ctx.laptop || ctx.cim.and_then(|c| c.slots) != Some(4) {
        return None;
    }
    let slots = [first.locator.trim(), second.locator.trim()];
    let board = ctx.cim.and_then(|c| c.board.as_ref());
    let known_board = ctx.vendor == BoardVendor::Asus
        && board.is_some_and(|b| b.product.trim().eq_ignore_ascii_case("TUF GAMING B550M-PLUS"));
    let slot_id = |label: &str| match label.to_ascii_uppercase().as_str() {
        "DIMM_A1" | "A1" => Some("A1"),
        "DIMM_A2" | "A2" => Some("A2"),
        "DIMM_B1" | "B1" => Some("B1"),
        "DIMM_B2" | "B2" => Some("B2"),
        _ => None,
    };
    let (status, summary) = match slots.map(slot_id) {
        [Some(a), Some(b)] if known_board && a != b => {
            if [a, b].contains(&"A2") && [a, b].contains(&"B2") {
                (Fine, t!("hardware.readings.slotsMatch"))
            } else {
                (Improve, t!("hardware.readings.slotsMismatch"))
            }
        }
        _ => (Unknown, t!("hardware.readings.slotsUnknown")),
    };
    let mut check = HardwareCheck::new(
        "ram-slot-placement",
        Cat::Memory,
        t!("hardware.readings.slotsTitle"),
        status,
        Medium,
        Hardware,
    )
    .summary(summary)
    .steps(vec![tr!("hardware.readings.slotsManual")]);
    if slots.iter().all(|s| !s.is_empty()) {
        check = check.current(slots.join(" / "));
    }
    if status == Improve {
        check = check
            .recommended("A2 / B2")
            .warning(t!("hardware.readings.slotsRecovery"));
    }
    Some(check)
}

// Exact model tokens from AMD and Intel specifications. A suffix can change the
// core count, particularly on mobile CPUs; never match a prefix.
fn cpu_spec(vendor: CpuVendor, name: &str) -> Option<(u32, u32)> {
    name.split_ascii_whitespace().find_map(|token| match (vendor, token) {
        (CpuVendor::Amd, "3600" | "3600X" | "5500" | "5600" | "5600G" | "5600X" | "7600" | "7600X" | "9600X") => {
            Some((6, 12))
        }
        (CpuVendor::Amd, "3700X" | "5700X" | "5700X3D" | "5800X" | "5800X3D" | "7700" | "7700X" | "9700X") => {
            Some((8, 16))
        }
        (CpuVendor::Amd, "7800X3D" | "9800X3D") => Some((8, 16)),
        (CpuVendor::Amd, "5900X" | "7900" | "7900X" | "7900X3D" | "9900X" | "9900X3D") => Some((12, 24)),
        (CpuVendor::Amd, "5950X" | "7950X" | "7950X3D" | "9950X" | "9950X3D") => Some((16, 32)),
        (CpuVendor::Intel, "I5-10400" | "I5-10400F" | "I5-11400" | "I5-11400F" | "I5-12400" | "I5-12400F") => {
            Some((6, 12))
        }
        (CpuVendor::Intel, "I5-12600K" | "I5-12600KF" | "I5-13400" | "I5-13400F" | "I5-14400" | "I5-14400F") => {
            Some((10, 16))
        }
        (CpuVendor::Intel, "I7-12700K" | "I7-12700KF") => Some((12, 20)),
        (CpuVendor::Intel, "I5-13600K" | "I5-13600KF" | "I5-14600K" | "I5-14600KF") => Some((14, 20)),
        (CpuVendor::Intel, "I7-13700K" | "I7-13700KF" | "I9-12900K" | "I9-12900KF") => Some((16, 24)),
        (CpuVendor::Intel, "I7-14700K" | "I7-14700KF") => Some((20, 28)),
        (CpuVendor::Intel, "I9-13900K" | "I9-13900KF" | "I9-14900K" | "I9-14900KF") => Some((24, 32)),
        _ => None,
    })
}

fn cpu_topology(ctx: &Ctx, name: &str) -> HardwareCheck {
    let base = |status| {
        HardwareCheck::new(
            "cpu-core-topology",
            Cat::Cpu,
            t!("hardware.readings.coresTitle"),
            status,
            Medium,
            Bios,
        )
        .steps(vec![tr!("hardware.readings.coresManual")])
    };
    let Some([processor]) = ctx.cim.map(|c| c.processors.as_slice()) else {
        return base(Unknown).summary(t!("hardware.readings.coresUnknown"));
    };
    let cores = processor.enabled_cores;
    let threads = processor.logical_processors;
    if cores == 0 || threads < cores || threads > cores.saturating_mul(2) {
        return base(Unknown).summary(t!("hardware.readings.coresUnknown"));
    }

    let current = tr!("hardware.readings.coreCounts", cores = cores, threads = threads);
    let Some((expected_cores, expected_threads)) = cpu_spec(ctx.cpu, name).filter(|_| !ctx.laptop) else {
        return base(Tip)
            .current(current)
            .summary(t!("hardware.readings.coreSpecUnknown"));
    };
    let expected = tr!(
        "hardware.readings.coreCounts",
        cores = expected_cores,
        threads = expected_threads
    );
    if cores > expected_cores || threads > expected_threads {
        return base(Unknown)
            .current(current)
            .summary(t!("hardware.readings.coreConflict"));
    }
    if cores == expected_cores && threads == expected_threads {
        return base(Fine).current(current).summary(t!("hardware.readings.coresMatch"));
    }
    let summary = if cores < expected_cores {
        t!("hardware.readings.coresFewer", expected = expected)
    } else {
        t!("hardware.readings.threadsFewer", expected = expected)
    };
    // HypervisorPresent is also true on a physical host running Hyper-V/VBS.
    let status = if ctx.hypervisor() == Some(false) {
        Improve
    } else {
        Unknown
    };
    base(status).current(current).summary(summary)
}

fn pcie_checks(ctx: &Ctx) -> Vec<HardwareCheck> {
    let gpus = real_gpus(ctx);
    gpus.into_iter()
        .enumerate()
        .filter(|(_, gpu)| is_discrete_gpu(&gpu.name, gpu_vendor(&gpu.pnp)))
        .map(|(index, gpu)| {
            let link = &gpu.link;
            let current = describe_link(link.speed, link.width);
            let maximum = describe_link(link.max_speed, link.max_width);
            let comparable = matches!((link.speed, link.width, link.max_speed, link.max_width),
            (Some(s), Some(w), Some(ms), Some(mw)) if s <= ms && w <= mw);
            let full = comparable && current == maximum;
            // Fewer lanes is worth checking; a lower generation alone is normal at idle.
            let (status, summary) = if full {
                (Fine, t!("hardware.readings.linkFull"))
            } else if gpu_vendor(&gpu.pnp) == GpuVendor::Intel {
                (Unknown, t!("hardware.readings.linkIntel"))
            } else if !comparable {
                (Unknown, t!("hardware.readings.linkUnknown"))
            } else if link.width != link.max_width {
                (Unknown, t!("hardware.readings.linkNarrow"))
            } else {
                (Tip, t!("hardware.readings.linkSlower"))
            };
            let mut check = HardwareCheck::new(
                format!("gpu-pcie-{index}"),
                Cat::Gpu,
                t!("hardware.readings.linkTitle", gpu = gpu.name),
                status,
                Medium,
                Hardware,
            )
            .summary(summary)
            .steps(vec![if ctx.laptop {
                tr!("hardware.readings.linkLaptop")
            } else {
                tr!("hardware.readings.linkManual")
            }]);
            if let Some(maximum) = maximum {
                check
                    .steps
                    .insert(0, tr!("hardware.readings.linkEndpoint", maximum = maximum));
            }
            if let Some(current) = current {
                check = check.current(current);
            }
            check
        })
        .collect()
}

fn describe_link(speed: Option<u32>, width: Option<u32>) -> Option<String> {
    match (speed, width) {
        (Some(speed), Some(width)) => Some(tr!("hardware.readings.linkValue", speed = speed, width = width)),
        (Some(speed), None) => Some(tr!("hardware.readings.linkSpeed", speed = speed)),
        (None, Some(width)) => Some(format!("×{width}")),
        (None, None) => None,
    }
}

pub(super) fn extend(ctx: &Ctx, checks: &mut Vec<HardwareCheck>) {
    let modules = memory_modules(ctx);
    checks.extend(mixed_memory(&modules, ctx.laptop));
    checks.push(memory_voltage(&modules));
    checks.extend(memory_slots(ctx, &modules));
    checks.extend(pcie_checks(ctx));

    let name = ctx.probe.cpu_name.to_ascii_uppercase();
    checks.push(cpu_topology(ctx, &name));
    if ctx.amd() && !ctx.laptop {
        checks.push(manual(
            "cpu-amd-boost",
            Cat::Cpu,
            Bios,
            Medium,
            ("hardware.readings.boostTitle", "hardware.readings.boostSummary"),
            vec![tr!("hardware.readings.boostAmd")],
        ));
    }
    if ctx.amd() && !ctx.laptop && name.contains("X3D") {
        let dual_ccd = name
            .split_ascii_whitespace()
            .any(|part| matches!(part, "7900X3D" | "7950X3D" | "9900X3D" | "9950X3D"));
        let mut steps = vec![tr!("hardware.readings.x3dManual")];
        if dual_ccd {
            steps.push(tr!("hardware.readings.x3dDual"));
        }
        checks.push(manual(
            "cpu-x3d-scheduling",
            Cat::Cpu,
            Bios,
            Medium,
            ("hardware.readings.x3dTitle", "hardware.readings.x3dSummary"),
            steps,
        ));
    }

    let cim = ctx.cim;
    // AMD's fix reached board BIOSes during 2022: from 2023 on there is nothing left to check.
    let old_bios = cim
        .and_then(|c| c.bios.as_ref())
        .and_then(|b| b.date.as_deref())
        .and_then(parse_wmi_date)
        .is_none_or(|date| date.year < 2023);
    let am4_board = cim.and_then(|c| c.board.as_ref()).is_some_and(|b| {
        let model = b.product.to_ascii_uppercase();
        model.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| {
            matches!(
                part.strip_suffix(['M', 'I', 'S']).unwrap_or(part),
                "A320" | "B350" | "X370" | "B450" | "X470" | "A520" | "B550" | "X570"
            )
        })
    });
    if ctx.amd() && !ctx.laptop && old_bios && am4_board {
        checks.push(manual(
            "bios-amd-ftpm-stutter",
            Cat::Bios,
            Bios,
            Low,
            ("hardware.readings.ftpmTitle", "hardware.readings.ftpmSummary"),
            vec![tr!("hardware.readings.ftpmManual")],
        ));
    }
    if ctx.cpu == CpuVendor::Intel && !ctx.laptop && is_intel_13_14_gen(&name) {
        checks.push(manual(
            "bios-intel-microcode",
            Cat::Bios,
            Bios,
            NO_FPS,
            ("hardware.readings.microcodeTitle", "hardware.readings.microcodeSummary"),
            vec![tr!("hardware.readings.microcodeManual")],
        ));
    }

    // Only worth showing while Resizable BAR isn't confirmed.
    let rebar_open = checks.iter().any(|c| c.id == "gpu-rebar" && c.status != Fine);
    if rebar_open && !ctx.laptop {
        checks.push(manual(
            "bios-csm-above4g",
            Cat::Gpu,
            Bios,
            Low,
            ("hardware.readings.above4gTitle", "hardware.readings.above4gSummary"),
            vec![
                tr!("hardware.readings.modelManual"),
                tr!("hardware.readings.above4gManual"),
            ],
        ));
    }
    // Only when there is a second adapter the game could land on.
    let gpus = real_gpus(ctx);
    let discrete = |g: &&GpuInfo| is_discrete_gpu(&g.name, gpu_vendor(&g.pnp));
    if gpus.iter().any(discrete) && !gpus.iter().all(discrete) {
        checks.push(manual(
            "gpu-integrated-use",
            Cat::Gpu,
            Windows,
            Medium,
            ("hardware.readings.igpuTitle", "hardware.readings.igpuSummary"),
            vec![tr!("hardware.readings.igpuManual")],
        ));
    }
    checks.push(manual(
        "security-dma-protection",
        Cat::Security,
        Windows,
        NO_FPS,
        ("hardware.readings.dmaTitle", "hardware.readings.dmaSummary"),
        vec![tr!("hardware.readings.dmaManual"), tr!("hardware.readings.dmaFirmware")],
    ));
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::bios_probe::PcieLink;

    fn fixture(json: &str) -> Probe {
        super::super::tests::probe(serde_json::from_str(json).unwrap())
    }

    fn row<'a>(report: &'a HardwareReport, id: &str) -> &'a HardwareCheck {
        report.checks.iter().find(|check| check.id == id).unwrap()
    }

    #[test]
    fn slots_voltage_and_cores_come_from_what_windows_reports() {
        let mut p = fixture(
            r#"{
            "Board":{"Manufacturer":"ASUSTeK COMPUTER INC.","Product":"TUF GAMING B550M-PLUS"},
            "System":{"PcType":1},"Slots":4,
            "Mem":[
                {"PartNumber":"CMK16GX4M2B3200C16","Speed":2133,"Configured":2133,"ConfiguredMv":1200,"MemType":26,"Locator":"DIMM_A1","CapacityMb":8192},
                {"PartNumber":"CMK16GX4M2B3200C16","Speed":2133,"Configured":2133,"ConfiguredMv":1200,"MemType":26,"Locator":"DIMM_B1","CapacityMb":8192}
            ],
            "Processors":{"EnabledCores":6,"LogicalProcessors":12}
        }"#,
        );
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "ram-xmp").status, Improve);
        assert_eq!(row(&report, "ram-slot-placement").status, Improve);
        assert_eq!(
            row(&report, "ram-slot-placement").recommended.as_deref(),
            Some("A2 / B2")
        );
        assert_eq!(row(&report, "ram-configured-voltage").status, Tip);
        assert_eq!(
            row(&report, "ram-configured-voltage").current.as_deref(),
            Some("1200 mV")
        );
        assert_eq!(row(&report, "cpu-core-topology").status, Fine);

        let cim = p.cim.as_mut().unwrap();
        cim.mem[0].locator = "DIMM_A2".into();
        cim.mem[1].locator = "DIMM_B2".into();
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "ram-slot-placement").status, Fine);
    }

    #[test]
    fn ftpm_guide_only_shows_for_am4_boards_with_an_old_bios() {
        let mut p = fixture(
            r#"{"System":{"PcType":1},"Board":{"Manufacturer":"Micro-Star","Product":"B450M PRO-VDH MAX"},
            "Bios":{"Date":"2021-06-01"}}"#,
        );
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "bios-amd-ftpm-stutter").status, Tip);
        p.cim.as_mut().unwrap().bios.as_mut().unwrap().date = Some("2024-02-01".into());
        let report = build_report(&p, Date::today());
        assert!(report.checks.iter().all(|c| c.id != "bios-amd-ftpm-stutter"));
    }

    #[test]
    fn guides_that_do_not_apply_are_not_listed() {
        let mut p = fixture(
            r#"{"System":{"PcType":1},"Gpus":{"Name":"NVIDIA GeForce RTX 4060","Pnp":"PCI\\VEN_10DE&DEV_2882","MaxRangeMb":8192}}"#,
        );
        let has = |report: &HardwareReport, id: &str| report.checks.iter().any(|c| c.id == id);
        let report = build_report(&p, Date::today());
        assert!(!has(&report, "bios-csm-above4g"));
        assert!(!has(&report, "gpu-integrated-use"));

        let gpus = &mut p.cim.as_mut().unwrap().gpus;
        gpus[0].max_range_mb = 256;
        gpus.push(GpuInfo {
            name: "Intel(R) UHD Graphics 770".into(),
            pnp: r"PCI\VEN_8086&DEV_4680".into(),
            ..Default::default()
        });
        let report = build_report(&p, Date::today());
        assert!(has(&report, "bios-csm-above4g"));
        assert!(has(&report, "gpu-integrated-use"));
    }
    #[test]
    fn mixed_modules_are_reported_and_slots_stay_unknown_on_other_boards() {
        let p = fixture(
            r#"{
            "Board":{"Manufacturer":"Other vendor","Product":"Other board"},"Slots":4,
            "Mem":[
                {"PartNumber":"CMK16GX4M2B3200C16","Configured":2133,"MemType":26,"Locator":"DIMM_A1","CapacityMb":8192},
                {"PartNumber":"F4-3600C16D-16GTZNC","Configured":2133,"MemType":26,"Locator":"DIMM_B1","CapacityMb":8192}
            ]
        }"#,
        );
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "ram-module-match").status, Improve);
        assert_eq!(row(&report, "ram-slot-placement").status, Unknown);
        assert!(row(&report, "ram-slot-placement").recommended.is_none());
    }

    #[test]
    fn hybrid_intel_reports_the_model_difference_without_guessing_the_switch() {
        let mut p = fixture(r#"{"System":{"PcType":1},"Processors":{"EnabledCores":24,"LogicalProcessors":24}}"#);
        p.cpu_vendor = "GenuineIntel".into();
        p.cpu_name = "Intel(R) Core(TM) i9-14900K".into();
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "cpu-core-topology").status, Improve);
        assert_eq!(
            row(&report, "cpu-core-topology").summary,
            t!(
                "hardware.readings.threadsFewer",
                expected = tr!("hardware.readings.coreCounts", cores = 24, threads = 32)
            )
        );
        assert_eq!(row(&report, "bios-intel-microcode").status, Tip);
        assert!(row(&report, "bios-intel-microcode").current.is_none());
        let cim = p.cim.as_mut().unwrap();
        cim.system.as_mut().unwrap().hypervisor = true;
        cim.processors[0].enabled_cores = 20;
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "cpu-core-topology").status, Unknown);
        assert_eq!(
            row(&report, "cpu-core-topology").summary,
            t!(
                "hardware.readings.coresFewer",
                expected = tr!("hardware.readings.coreCounts", cores = 24, threads = 32)
            )
        );
    }

    #[test]
    fn laptops_get_no_desktop_firmware_guides() {
        let mut p = fixture(
            r#"{
            "Board":{"Manufacturer":"ASUSTeK COMPUTER INC.","Product":"Laptop"},"System":{"PcType":2},"Slots":4,
            "Mem":[{"PartNumber":"KF560C36BBE-16","Configured":4800,"MemType":34,"CapacityMb":16384}],
            "Processors":{"EnabledCores":8,"LogicalProcessors":16}
        }"#,
        );
        p.cpu_name = "AMD Ryzen 9 7945HX3D with Radeon Graphics".into();
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "cpu-core-topology").status, Tip);
        assert!(report.checks.iter().all(|item| item.id != "cpu-amd-boost"));
    }

    #[test]
    fn x3d_guidance_only_mentions_cross_chiplet_scheduling_for_known_models() {
        for (model, dual) in [("7800X3D", false), ("7950X3D", true), ("9900X3D", true)] {
            let mut p = fixture(r#"{"System":{"PcType":1}}"#);
            p.cpu_name = format!("AMD Ryzen {model} 3D V-Cache Processor");
            let report = build_report(&p, Date::today());
            let x3d = row(&report, "cpu-x3d-scheduling");
            assert_eq!(x3d.status, Tip);
            assert_eq!(x3d.steps.contains(&tr!("hardware.readings.x3dDual")), dual);
        }
    }

    #[test]
    fn pcie_idle_or_narrow_links_are_not_faults_and_native_x8_is_valid() {
        let mut p = fixture(r#"{"Gpus":{"Name":"NVIDIA GeForce RTX 4060","Pnp":"PCI\\VEN_10DE&DEV_2882"}}"#);
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "gpu-pcie-0").status, Unknown);
        for (speed, width, status, key) in [
            (1, 8, Tip, "hardware.readings.linkSlower"),
            (4, 4, Unknown, "hardware.readings.linkNarrow"),
            (4, 8, Fine, "hardware.readings.linkFull"),
        ] {
            p.cim.as_mut().unwrap().gpus[0].link = PcieLink {
                speed: Some(speed),
                width: Some(width),
                max_speed: Some(4),
                max_width: Some(8),
            };
            let report = build_report(&p, Date::today());
            assert_eq!(row(&report, "gpu-pcie-0").status, status);
            assert_eq!(row(&report, "gpu-pcie-0").summary, t!(key));
            assert!(row(&report, "gpu-pcie-0").recommended.is_none());
        }

        let gpu = &mut p.cim.as_mut().unwrap().gpus[0];
        gpu.name = "Intel(R) Arc(TM) A770 Graphics".into();
        gpu.pnp = r"PCI\VEN_8086&DEV_56A0".into();
        gpu.link = PcieLink::default();
        let report = build_report(&p, Date::today());
        assert_eq!(row(&report, "gpu-pcie-0").summary, t!("hardware.readings.linkIntel"));
    }

    #[test]
    fn missing_and_inconsistent_firmware_data_get_manual_steps() {
        let mut p =
            fixture(r#"{"System":{"PcType":1},"Processors":{"EnabledCores":6,"LogicalProcessors":4294967295}}"#);
        p.cim.as_mut().unwrap().bios = Some(crate::hardware::probe::BiosInfo {
            date: Some("2025-10-€".into()),
            ..Default::default()
        });
        let report = build_report(&p, Date::today());
        for id in ["ram-xmp", "ram-configured-voltage", "cpu-core-topology"] {
            let check = row(&report, id);
            assert_eq!(check.status, Unknown);
            assert!(!check.steps.is_empty());
        }
        for locale in ["en", "pt-BR"] {
            let counts = t!("hardware.readings.coreCounts", locale = locale, cores = 6, threads = 12);
            assert!(counts.contains(if locale == "en" { "cores" } else { "núcleos" }));
            assert!(!t!("hardware.readings.dmaManual", locale = locale).starts_with("hardware."));
        }
    }
}

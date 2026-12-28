use super::*;
use orca_config::enums::GCodeFlavor::*;

impl GCodeProcessor {
    pub(super) fn command(&mut self, line: &GCodeLine<'_>) {
        let flavor = self.config.gcode_flavor;
        let cmd = line.cmd();
        let value = |key| line.has_value(key);
        let s = value('S');
        match cmd {
            "VG1" | "vg1" => self.virtual_move(line),
            "M6211" if self.config.printer_model.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("elegoo")) => {
                self.elegoo(line)
            }
            "M622" if value('J').is_some_and(|j| j.round() == 1.) => self.tags.measure = true,
            "M623" => self.tags.measure = false,
            "M400" if self.tags.skip_delays && (s.is_some() || value('P').is_some()) => {}
            "M702" if line.axis_pos('C').is_some() => {
                self.tags.loaded = false;
                self.synchronize(0., MoveType::Noop);
            }
            "M1020" => {
                if let Some(id) = line.raw.get(7..) {
                    self.select_tool(id, value('H'));
                }
            }
            "M108" | "M135" if cmd == "M108" && flavor == Sailfish || cmd == "M135" && flavor == MakerWare => {
                if let Some((_, id)) = line.raw.split_once('T') {
                    self.tool(id);
                }
            }
            t if t.starts_with(['T', 't']) => self.select_tool(&t[1..], value('H')),
            "G28" => {
                let mut homed = [false; 3];
                for word in line.raw.split(';').next().unwrap().split_ascii_whitespace().skip(1) {
                    let w = word.to_ascii_uppercase();
                    let bytes = w.as_bytes();
                    if bytes.iter().all(|b| matches!(b, b'X'..=b'Z')) {
                        for b in bytes {
                            homed[(b - b'X') as usize] = true;
                        }
                    } else if matches!(bytes[0], b'X'..=b'Z')
                        && matches!(bytes.get(1), Some(b'0'..=b'9' | b'+' | b'-' | b'.'))
                    {
                        homed[(bytes[0] - b'X') as usize] = true;
                    }
                }
                if !homed.contains(&true) {
                    homed.fill(true);
                }
                self.pos.homing = true;
                self.linear(std::array::from_fn(|i| (i < 3 && homed[i]).then_some(0.)), None, None, None);
                self.pos.homing = false;
                for (i, h) in homed.into_iter().enumerate() {
                    if h {
                        self.pos.known[i] = false;
                        self.pos.origin_known[i] = true;
                    }
                }
            }
            "G4" | "M400" => {
                if let Some(t) = s.or_else(|| value('P').map(|x| (x as f64 * 0.001) as f32)) {
                    self.synchronize(t, MoveType::Noop);
                } else if flavor == Klipper && cmd == "M400" {
                    self.synchronize(0., MoveType::Noop);
                }
            }
            "G29" if (!self.bbl || self.tags.measure) && !self.status.homing_delay => {
                self.synchronize(260., MoveType::Noop);
                self.status.homing_delay = true;
            }
            "G10" if flavor == RepRapFirmware && "PRSLXYZ".chars().any(|a| line.axis_pos(a).is_some()) => {
                if let Some(t) = s
                    && value('P').is_none_or(|x| x as i32 == self.current.tool as i32)
                {
                    self.current.temperature = t.max(0.);
                }
            }
            "G10" | "G11" => {
                let rate = self.current.feedrate;
                let c = &self.config;
                // The program looks up the extruder here, though the values are those of the filaments.
                let id = self.extruder();
                let len = *get_at(&c.retraction_length, id);
                let (e, f) = if cmd == "G10" {
                    (-len, get_at(&c.retraction_speed, id))
                } else {
                    (len + get_at(&c.retract_restart_extra, id), get_at(&c.deretraction_speed, id))
                };
                self.status.g1 = self.status.g1.wrapping_sub(1);
                self.linear([None, None, None, Some(e as f32 as f64)], Some((f * 60.) as f32 as f64), None, None);
                self.current.feedrate = rate;
            }
            "G22" => self.store(MoveType::Retract),
            "G23" => self.store(MoveType::Unretract),
            "M1" => self.synchronize(0., MoveType::Noop),
            "SYNC" => {
                if let Some(t) = value('T') {
                    self.synchronize(t, MoveType::Noop);
                }
            }
            "M104" | "M109" | "VM104" | "VM109" => {
                let wait = cmd.ends_with("109");
                if wait && flavor == Klipper {
                    self.synchronize(0., MoveType::Noop);
                }
                if let Some(t) = if wait { value('R').or(s) } else { s } {
                    let id = if self.bbl {
                        self.current.tool as usize
                    } else {
                        value('T').map_or(self.current.tool as usize, |x| x as usize)
                    };
                    if let Some(temp) = self.tags.temps.get_mut(id) {
                        *temp = t;
                        if id == self.current.tool as usize {
                            self.current.temperature = t;
                        }
                    }
                }
            }
            "M106" if !line.has(Axis::P) || line.value(Axis::P) == 1. => {
                self.current.fan_speed = s.map_or(100., |x| (100. / 255.) * x)
            }
            "M107" => self.current.fan_speed = 0.,
            "M132" => {
                for (i, &a) in ['X', 'Y', 'Z', 'E'].iter().enumerate() {
                    if line.axis_pos(a).is_some() {
                        self.pos.origin[i] = 0.;
                    }
                }
            }
            "M140" | "M190" => {
                if cmd == "M190" && flavor == Klipper {
                    self.synchronize(0., MoveType::Noop);
                }
                if let Some(t) = s {
                    self.status.bed = self.status.bed.max(t as i32);
                }
            }
            "M191" if s.is_some_and(|t| t > 40.) => self.synchronize(720., MoveType::Noop),
            "M201" | "M203" | "M204" | "M205" | "M566" | "M221" => self.limits_command(line),
            "M401" if flavor == Repetier => self.status.cached_rate = Some(self.current.feedrate),
            "M402" if flavor == Repetier => {
                if let Some(rate) = self.status.cached_rate {
                    self.current.feedrate = rate;
                }
            }
            "M900" | "M572" => {
                if let Some(v) = if cmd == "M900" { value('K') } else { s } {
                    self.current.pressure_advance = v.max(0.);
                }
            }
            _ if flavor == Klipper && matches!(cmd.as_bytes().first(), Some(b'S' | b's' | b'R' | b'r')) => {
                self.klipper_command(line)
            }
            _ => {}
        }
    }
    fn limits_command(&mut self, line: &GCodeLine<'_>) {
        let cmd = line.cmd();
        let flavor = self.config.gcode_flavor;
        let val = |a| line.has_value(a);
        for (i, l) in self.limits.iter_mut().enumerate() {
            if i != 0 && self.status.g1 == 0 && cmd != "M566" && cmd != "M221" && !(flavor == Klipper && cmd == "M204")
            {
                continue;
            }
            match cmd {
                "M204" => {
                    let s = val('S');
                    let t = val('T');
                    let p = val('P');
                    if flavor == Klipper {
                        if let Some(x) = s.or_else(|| p.zip(t).map(|(a, b)| a.min(b)))
                            && x > 0.
                        {
                            l.extrusion = x;
                            l.travel = x;
                        }
                    } else {
                        let values = if s.is_some() { [s, t, s] } else { [p, val('R'), t] };
                        for ((dst, max), x) in
                            [&mut l.extrusion, &mut l.retract, &mut l.travel].into_iter().zip(l.max).zip(values)
                        {
                            if let Some(x) = x {
                                *dst = if max == 0. { x } else { x.min(max) };
                            }
                        }
                    }
                }
                "M221" => {
                    if let Some(s) = val('S')
                        && val('T').is_none()
                    {
                        l.factor = s * 0.01;
                    }
                }
                _ => {
                    for (j, &a) in AXES[..4].iter().enumerate() {
                        if !line.has(a) {
                            continue;
                        }
                        let v = line.value(a);
                        match cmd {
                            "M201" => {
                                let limit = v * if matches!(flavor, RepRapSprinter | RepRapFirmware) {
                                    1.
                                } else {
                                    self.pos.scale()
                                };
                                for slot in &mut l.axes {
                                    slot.acc[j] = limit;
                                }
                            }
                            "M203" if flavor != Repetier => {
                                let limit = v * if matches!(flavor, MarlinLegacy | MarlinFirmware | Smoothie | Klipper)
                                {
                                    1.
                                } else {
                                    1. / 60.
                                };
                                for slot in &mut l.axes {
                                    slot.speed[j] = limit;
                                }
                            }
                            "M205" => {
                                l.jerk[j] = v;
                                if j == 0 {
                                    l.jerk[1] = v;
                                }
                            }
                            "M566" => l.jerk[j] = v * (1. / 60.),
                            _ => {}
                        }
                    }
                    if cmd == "M205" {
                        if let Some(v) = val('S') {
                            l.min[0] = v;
                        }
                        if let Some(v) = val('T') {
                            l.min[1] = v;
                        }
                        if flavor == MarlinFirmware
                            && let Some(v) = val('J')
                        {
                            l.jd = v;
                        }
                    }
                }
            }
        }
    }
    fn klipper_command(&mut self, line: &GCodeLine<'_>) {
        let raw = line.raw.split(';').next().unwrap();
        let args = raw.replace(" =", "=").replace("= ", "=");
        let params: Vec<_> = args.split_ascii_whitespace().filter_map(|w| w.split_once('=')).collect();
        let param = |name: &str| params.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|x| x.1);
        let name = param("NAME").unwrap_or("default");
        match line.cmd().to_ascii_uppercase().as_str() {
            "SAVE_GCODE_STATE" => {
                self.status.saved.insert(
                    name.into(),
                    (
                        self.pos.origin,
                        self.pos.end,
                        self.pos.relative,
                        self.pos.relative_e,
                        self.current.feedrate,
                        self.pos.known,
                        self.pos.origin_known,
                    ),
                );
            }
            "RESTORE_GCODE_STATE" => {
                if let Some(&(origin, end, rel, rele, rate, known, origin_known)) = self.status.saved.get(name) {
                    self.pos.origin_known = origin_known;
                    self.pos.origin[..3].copy_from_slice(&origin[..3]);
                    if param("MOVE").unwrap_or("0") != "0" {
                        let speed = param("MOVE_SPEED")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|v| v.is_finite() && *v > 0.)
                            .unwrap_or(rate);
                        self.pos.relative = false;
                        self.linear(
                            std::array::from_fn(|i| (i < 3).then_some(end[i] - origin[i])),
                            Some(speed as f64 / (1f32 / 60.) as f64),
                            None,
                            None,
                        );
                        self.pos.known = known;
                    }
                    self.pos.relative = rel;
                    self.pos.relative_e = rele;
                    self.current.feedrate = rate;
                    self.pos.origin[3] = origin[3];
                    self.pos.end[3] = end[3];
                }
            }
            "SET_PRESSURE_ADVANCE" => {
                if let Some(x) = param("ADVANCE").and_then(|x| x.parse::<f32>().ok())
                    && x >= 0.
                {
                    self.current.pressure_advance = x;
                }
            }
            "SET_VELOCITY_LIMIT" => {
                let ratio = params.iter().any(|(k, v)| {
                    k.eq_ignore_ascii_case("MINIMUM_CRUISE_RATIO")
                        && v.parse::<f32>().is_ok_and(|x| (0.0..1.0).contains(&x))
                });
                for (key, s) in params {
                    let Ok(v) = s.parse::<f32>() else { continue };
                    if !v.is_finite() || v < 0. {
                        continue;
                    }
                    for (l, m) in self.limits.iter_mut().zip(&mut self.machines) {
                        match key.to_ascii_uppercase().as_str() {
                            "ACCEL" if v > 0. => {
                                l.extrusion = v;
                                l.travel = v;
                            }
                            "MINIMUM_CRUISE_RATIO" if v < 1. => {
                                if m.priming && m.requested_accel_to_decel >= 0. {
                                    m.junction_flush -= 1.;
                                }
                                m.minimum_cruise_ratio = v;
                                m.requested_accel_to_decel = -1.;
                            }
                            "ACCEL_TO_DECEL" if v > 0. && !ratio => {
                                if m.priming && m.requested_accel_to_decel < 0. {
                                    m.junction_flush += 1.;
                                }
                                m.requested_accel_to_decel = v;
                            }
                            "SQUARE_CORNER_VELOCITY" => l.jerk[..2].fill(v),
                            "VELOCITY" if v > 0. => l.axes[0].speed[..2].fill(v),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn elegoo(&mut self, line: &GCodeLine<'_>) {
        let c = &self.config;
        let map: Vec<_> =
            c.filament_map.iter().take(self.tags.colors.len()).map(|&x| (x - 1).max(0) as usize).collect();
        let volumes: Vec<_> = c.nozzle_volume.iter().map(|&x| x as f32).collect();
        let old = self.tags.tool;
        let mut remaining = volumes.clone();
        let mut state = crate::elegoo::ElegooState {
            map: &map,
            model: &c.printer_model,
            current: old,
            position: [self.pos.start[0], self.pos.start[1]],
            temperatures: &mut self.tags.temps,
            nozzle_volumes: &volumes,
            remaining: &mut remaining,
            diameters: &self.result.filament.usage.diameters,
        };
        let Some(change) = state.m6211(line) else { return };
        self.config.machine_unload_filament_time = 0.;
        self.config.machine_load_filament_time = change.seconds as f64;
        self.tool(&change.filament.to_string());
        self.current.temperature = self.tags.temps[self.current.tool as usize];
        if let Some(prev) = old {
            self.result.filament.flush(prev, change.previous_flush);
        }
        self.result.filament.flush(change.filament, change.new_flush);
        let tool = self.extruder();
        if let Some(&v) = remaining.get(tool) {
            self.status.remaining = if v > 0. { self.status.remaining - change.new_flush } else { 0. };
            self.tags.remaining.insert(tool, self.status.remaining);
        }
    }
    // Virtual moves are timed without creating a preview vertex.
    fn virtual_move(&mut self, line: &GCodeLine<'_>) {
        self.status.g1 = self.status.g1.wrapping_add(1);
        for (i, &axis) in AXES[..4].iter().enumerate() {
            if line.has(axis) {
                let base = if self.pos.relative || (i == 3 && self.pos.relative_e) {
                    self.pos.start[i]
                } else {
                    self.pos.origin[i]
                };
                self.pos.end[i] = base + (line.value(axis) * self.pos.scale()) as f64;
            }
        }
        if line.has(Axis::F) {
            self.current.feedrate = line.value(Axis::F) * (1. / 60.);
        }
        let d = self.pos.delta();
        let [x, y, z, e] = d;
        if d.iter().all(|&x| x as f32 == 0.) {
            return;
        }
        let kind = if self.status.wiping {
            MoveType::Wipe
        } else if x == 0. && y == 0. && z == 0. {
            if e < 0. { MoveType::Retract } else { MoveType::Unretract }
        } else if e > 0. && (x != 0. || y != 0.) {
            MoveType::Extrude
        } else {
            MoveType::Travel
        };
        if kind == MoveType::Unretract && self.tags.virtual_flush {
            let f = &mut self.result.filament;
            let id = self.current.tool as usize;
            let radius = 0.5 * f.usage.diameters[id];
            let volume = (std::f32::consts::PI * (radius * radius)) as f64 * e;
            let volume = volume as f32;
            let prev = self.status.remaining.min(volume);
            f.flush(self.status.previous_tool, prev);
            f.flush(id, volume - prev);
            self.status.remaining -= prev;
        }
        let sq = (x * x + y * y + z * z) as f32;
        for (m, l) in self.machines.iter_mut().zip(&mut self.limits) {
            if m.enabled {
                let b = TimeBlock {
                    kind,
                    skip: self.status.skip,
                    line_id: self.status.g1,
                    layer_id: self.status.layer.max(1),
                    prepare: self.status.prepare,
                    distance: if sq > 0. { sq.sqrt() } else { e.abs() as f32 },
                    ..Default::default()
                };
                l.enqueue(m, b, d, self.current.feedrate, None);
            }
        }
    }
}

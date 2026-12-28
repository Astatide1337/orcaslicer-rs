use crate::statistics::Statistics;
use orca_toolpath::ExtrusionRole as Role;
use std::{collections::BTreeMap, f64::consts::PI};

#[derive(Default)]
pub struct Filaments {
    pub usage: Statistics,
    pub by_color: Vec<f64>,
    pub by_role: BTreeMap<u8, (f64, f64)>,
    pub retracted: Vec<f64>,
    pub recent_change: bool,
    color: f64,
    model: f64,
    support: f64,
    tower: f64,
    total: f64,
    role: f64,
}
impl Filaments {
    pub fn track(&mut self, mut volume: f64, id: usize, parking: f64, loading: f64) -> f64 {
        if self.retracted.len() <= id {
            self.retracted.resize(id + 1, parking);
        }
        if std::mem::take(&mut self.recent_change) {
            volume -= loading;
        }
        let debt = &mut self.retracted[id];
        *debt -= volume;
        if *debt < 0. { -std::mem::take(debt) } else { 0. }
    }
    pub fn increase(&mut self, volume: f64, role: Role) {
        match role {
            Role::SupportMaterial | Role::SupportMaterialInterface | Role::SupportTransition => self.support += volume,
            Role::WipeTower => self.tower += volume,
            _ => {
                self.color += volume;
                self.model += volume;
            }
        }
        self.role += volume;
        self.total += volume;
    }
    pub fn flush(&mut self, id: usize, v: f32) {
        if v != 0. {
            *self.usage.flush.entry(id).or_default() += v as f64;
            *self.usage.total.entry(id).or_default() += v as f64;
        }
    }
    pub fn finish_color(&mut self) {
        if self.color != 0. {
            self.by_color.push(std::mem::take(&mut self.color));
        }
    }
    pub fn finish_role(&mut self, id: usize, role: Role) {
        if self.role != 0. {
            let r = 0.5 * self.usage.diameters[id] as f64;
            let e = self.by_role.entry(role as u8).or_default();
            e.0 += self.role / (PI * (r * r)) * 0.001;
            e.1 += self.role * self.usage.densities[id] as f64 * 0.001;
            self.role = 0.;
        }
    }
    pub fn finish(&mut self, id: usize, role: Role) {
        self.finish_color();
        self.finish_role(id, role);
        self.finish_volumes(id);
    }
    pub fn finish_tower(&mut self, id: usize) {
        if self.tower != 0. {
            *self.usage.prime_tower.entry(id).or_default() += std::mem::take(&mut self.tower);
        }
    }
    pub fn finish_volumes(&mut self, id: usize) {
        let s = &mut self.usage;
        for (map, v) in [
            (&mut s.model, &mut self.model),
            (&mut s.support, &mut self.support),
            (&mut s.prime_tower, &mut self.tower),
            (&mut s.total, &mut self.total),
        ] {
            if *v != 0. {
                *map.entry(id).or_default() += std::mem::take(v);
            }
        }
    }
}

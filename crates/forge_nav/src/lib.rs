//! Поиск пути по сетке. Высота ячейки даёт подъёмы и этажность одного слоя; мосты над дорогой не поддержаны.
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub type P = [f32; 3];

#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub origin: [f32; 2],
    pub cell: f32,
    pub w: usize,
    pub h: usize,
    /// Высота пола; NaN: пройти нельзя.
    pub floor: Vec<f32>,
    /// Во сколько раз ячейка дороже обычной.
    pub cost: Vec<u8>,
    pub climb: f32,
}

impl Grid {
    pub fn new(origin: [f32; 2], cell: f32, w: usize, h: usize, climb: f32) -> Grid {
        Grid { origin, cell: cell.max(0.01), w, h, floor: vec![0.0; w * h], cost: vec![1; w * h], climb }
    }
    pub fn cell_at(&self, p: P) -> Option<usize> {
        let x = ((p[0] - self.origin[0]) / self.cell).floor();
        let z = ((p[2] - self.origin[1]) / self.cell).floor();
        (x >= 0.0 && z >= 0.0 && (x as usize) < self.w && (z as usize) < self.h).then(|| z as usize * self.w + x as usize)
    }
    pub fn point(&self, i: usize) -> P {
        [self.origin[0] + ((i % self.w) as f32 + 0.5) * self.cell, self.floor[i], self.origin[1] + ((i / self.w) as f32 + 0.5) * self.cell]
    }
    pub fn open(&self, i: usize) -> bool {
        !self.floor[i].is_nan()
    }
    /// Закрывает прямоугольник вместе с запасом на толщину идущего.
    pub fn block(&mut self, min: [f32; 2], max: [f32; 2], radius: f32) {
        let to = |v: f32, o: f32| ((v - o) / self.cell).floor();
        let (x0, x1) = (to(min[0] - radius, self.origin[0]).max(0.0) as usize, to(max[0] + radius, self.origin[0]));
        let (z0, z1) = (to(min[1] - radius, self.origin[1]).max(0.0) as usize, to(max[1] + radius, self.origin[1]));
        if x1 < 0.0 || z1 < 0.0 {
            return;
        }
        for z in z0..=(z1 as usize).min(self.h.saturating_sub(1)) {
            for x in x0..=(x1 as usize).min(self.w.saturating_sub(1)) {
                self.floor[z * self.w + x] = f32::NAN;
            }
        }
    }
    fn near_open(&self, i: usize) -> Option<usize> {
        let (x, z) = ((i % self.w) as i32, (i / self.w) as i32);
        (0..12i32).find_map(|r| {
            (-r..=r).flat_map(|a| [(a, -r), (a, r), (-r, a), (r, a)]).filter_map(|(dx, dz)| {
                let (nx, nz) = (x + dx, z + dz);
                (nx >= 0 && nz >= 0 && nx < self.w as i32 && nz < self.h as i32).then(|| nz as usize * self.w + nx as usize)
            }).filter(|n| self.open(*n)).min_by_key(|n| { let (dx, dz) = ((*n % self.w) as i32 - x, (*n / self.w) as i32 - z); dx * dx + dz * dz })
        })
    }
    fn links(&self, i: usize) -> impl Iterator<Item = (usize, u32)> + '_ {
        let (x, z) = ((i % self.w) as i32, (i / self.w) as i32);
        const D: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
        D.into_iter().filter_map(move |(dx, dz)| {
            let at = |x: i32, z: i32| (x >= 0 && z >= 0 && x < self.w as i32 && z < self.h as i32).then(|| z as usize * self.w + x as usize);
            let n = at(x + dx, z + dz)?;
            let step = |n: usize| self.open(n) && (self.floor[n] - self.floor[i]).abs() <= self.climb;
            // Наискосок только если оба угла свободны: иначе идущий заденет стену.
            if !step(n) || (dx != 0 && dz != 0 && !(step(at(x + dx, z)?) && step(at(x, z + dz)?))) {
                return None;
            }
            Some((n, if dx != 0 && dz != 0 { 14 } else { 10 } * self.cost[n].max(1) as u32))
        })
    }

    /// Путь от a до b. Если до цели не дойти, ведёт как можно ближе.
    pub fn path(&self, a: P, b: P) -> Option<Vec<P>> {
        let start = self.near_open(self.cell_at(a)?)?;
        let goal = self.near_open(self.cell_at(b)?)?;
        let far = |i: usize| {
            let dx = (i % self.w).abs_diff(goal % self.w) as u32;
            let dz = (i / self.w).abs_diff(goal / self.w) as u32;
            10 * dx.max(dz) + 4 * dx.min(dz)
        };
        let mut best = vec![u32::MAX; self.floor.len()];
        let mut from = vec![usize::MAX; self.floor.len()];
        let mut open = BinaryHeap::from([(Reverse(far(start)), Reverse(0u32), start)]);
        best[start] = 0;
        let mut nearest = start;
        while let Some((_, Reverse(d), i)) = open.pop() {
            if d > best[i] {
                continue;
            }
            if far(i) < far(nearest) {
                nearest = i;
            }
            if i == goal {
                break;
            }
            for (n, c) in self.links(i) {
                let nd = d + c;
                if nd < best[n] {
                    best[n] = nd;
                    from[n] = i;
                    open.push((Reverse(nd + far(n)), Reverse(nd), n));
                }
            }
        }
        let mut cells = vec![nearest];
        while from[*cells.last().unwrap()] != usize::MAX {
            cells.push(from[*cells.last().unwrap()]);
        }
        cells.reverse();
        // Спрямление: выкидываем точки, мимо которых можно пройти по прямой.
        let mut out = vec![self.point(cells[0])];
        let mut i = 0;
        while i + 1 < cells.len() {
            let mut j = cells.len() - 1;
            while j > i + 1 && !self.clear(cells[i], cells[j]) {
                j = i + 1 + (j - i - 1) / 2;
            }
            out.push(self.point(cells[j]));
            i = j;
        }
        if nearest == goal && self.cell_at(b) == Some(goal) {
            *out.last_mut().unwrap() = [b[0], self.floor[goal], b[2]];
        }
        Some(out)
    }

    fn clear(&self, a: usize, b: usize) -> bool {
        let (ax, az) = ((a % self.w) as f32, (a / self.w) as f32);
        let (bx, bz) = ((b % self.w) as f32, (b / self.w) as f32);
        let n = ((bx - ax).abs().max((bz - az).abs()) * 3.0).ceil() as usize;
        let mut last = a;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let (x, z) = (ax + (bx - ax) * t, az + (bz - az) * t);
            // Проверяем с запасом в четверть ячейки в обе стороны.
            for (ox, oz) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                let i = (z + oz).round() as usize * self.w + (x + ox).round() as usize;
                if i >= self.floor.len() || !self.open(i) || self.cost[i] > self.cost[a] {
                    return false;
                }
            }
            let i = z.round() as usize * self.w + x.round() as usize;
            if (self.floor[i] - self.floor[last]).abs() > self.climb {
                return false;
            }
            last = i;
        }
        true
    }
}

/// Толпа: поправка скорости, чтобы не налезать на соседей.
pub fn avoid(me: P, wish: P, radius: f32, others: &[(P, f32)]) -> P {
    let speed = (wish[0] * wish[0] + wish[2] * wish[2]).sqrt();
    let (mut x, mut z) = (wish[0], wish[2]);
    for (o, r) in others {
        let (dx, dz) = (me[0] - o[0], me[2] - o[2]);
        let d = (dx * dx + dz * dz).sqrt().max(0.001);
        let room = (radius + r) * 1.6;
        if d < room {
            let push = (room - d) / room * speed.max(0.5) * 1.5;
            // Немного вбок: двое лицом к лицу расходятся, а не толкаются.
            x += (dx + dz * 0.35) / d * push;
            z += (dz - dx * 0.35) / d * push;
        }
    }
    let n = (x * x + z * z).sqrt();
    if n > speed && n > 0.0 { [x / n * speed, wish[1], z / n * speed] } else { [x, wish[1], z] }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn len(p: &[P]) -> f32 {
        p.windows(2).map(|w| ((w[0][0] - w[1][0]).powi(2) + (w[0][2] - w[1][2]).powi(2)).sqrt()).sum()
    }
    #[test]
    fn goes_around_a_wall_and_straight_when_free() {
        let mut g = Grid::new([0.0, 0.0], 0.5, 80, 80, 0.6);
        let free = g.path([1.0, 0.0, 1.0], [38.0, 0.0, 30.0]).unwrap();
        assert_eq!(free.len(), 2, "по прямой");
        g.block([20.0, 0.0], [21.0, 35.0], 0.5);
        let around = g.path([1.0, 0.0, 10.0], [38.0, 0.0, 10.0]).unwrap();
        assert!(len(&around) > 60.0 && len(&around) < 75.0, "{}", len(&around));
        assert!(around.iter().all(|p| g.open(g.cell_at(*p).unwrap())));
        g.block([20.0, 0.0], [21.0, 40.0], 0.5);
        let stuck = g.path([1.0, 0.0, 10.0], [38.0, 0.0, 10.0]).unwrap();
        assert!(stuck.last().unwrap()[0] < 20.0, "ближе всего к цели");
    }
    #[test]
    fn slopes_cost_and_big_grids() {
        let mut g = Grid::new([0.0, 0.0], 1.0, 400, 400, 0.6);
        for z in 0..400 { for x in 200..400 { g.floor[z * 400 + x] = 2.0; } }
        for x in 195..200 { g.floor[300 * 400 + x] = (x - 194) as f32 * 0.4; }
        let t = std::time::Instant::now();
        let p = g.path([5.0, 0.0, 5.0], [390.0, 0.0, 5.0]).unwrap();
        assert_eq!(p.last().unwrap()[1], 2.0);
        assert!(p.iter().any(|p| (p[2] - 300.5).abs() < 1.5), "подъём только по склону: {p:?}");
        assert!(t.elapsed().as_millis() < 900, "{:?}", t.elapsed());
    }
    #[test]
    fn crowd_pushes_apart() {
        let v = avoid([0.0; 3], [1.0, 0.0, 0.0], 0.5, &[([0.8, 0.0, 0.0], 0.5)]);
        assert!(v[0] < 0.7 && v[2].abs() > 0.05);
    }
}

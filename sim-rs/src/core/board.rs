//! port of core/board.ts
//!
//! Pure cell queries are methods on [`Board`] (`sim.board.get_adjacent_cells(x, y, false)`).
//! Functions that read/write entities or consume RNG take the whole simulation and live here as
//! free functions (`board::swap_cells(sim, ...)`, `board::get_fly_away_cell(sim, entity)`).

use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::enums::*;
use crate::js;
use crate::js::OrderedSet;
use crate::utils::distance::{distance_c, distance_m};
use crate::utils::orientation::{orientation_array_index, orientation_knockback, orientation_vector, ORIENTATION_ARRAY};
use crate::utils::random::pick_random_in;

/// upstream `Cell = { x, y, value }`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub value: Option<Eid>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyAwayCell {
    pub x: i32,
    pub y: i32,
    pub target: Eid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistCell {
    pub x: i32,
    pub y: i32,
    pub distance: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetCell {
    pub x: i32,
    pub y: i32,
    pub distance: i32,
    pub target: Eid,
}

#[derive(Clone)]
pub struct Board {
    pub rows: i32,
    pub columns: i32,
    /// `cells[columns * y + x]`
    pub cells: Vec<Option<Eid>>,
    pub board_effects: Vec<OrderedSet<EffectEnum>>,
}

impl Board {
    // port of board.ts:constructor
    pub fn new(rows: i32, columns: i32) -> Board {
        Board { rows, columns, cells: vec![None; (rows * columns) as usize], board_effects: vec![OrderedSet::new(); (rows * columns) as usize] }
    }

    // port of board.ts:getEntityOnCell
    pub fn get_entity_on_cell(&self, x: i32, y: i32) -> Option<Eid> {
        if self.is_on_board(x, y) { self.cells[(self.columns * y + x) as usize] } else { None }
    }

    // port of board.ts:isOnBoard
    pub fn is_on_board(&self, x: i32, y: i32) -> bool {
        x >= 0 && x < self.columns && y >= 0 && y < self.rows
    }

    fn cell(&self, x: i32, y: i32) -> Cell {
        Cell { x, y, value: self.cells[(self.columns * y + x) as usize] }
    }

    /// `board.forEach((x, y, value) => ...)` order: row-major from (0,0).
    pub fn for_each_cell(&self) -> Vec<Cell> {
        let mut v = Vec::with_capacity(self.cells.len());
        for y in 0..self.rows {
            for x in 0..self.columns {
                v.push(self.cell(x, y));
            }
        }
        v
    }

    /// The entities on the board in `board.forEach` / `board.cells` order.
    pub fn entities(&self) -> Vec<Eid> {
        self.cells.iter().flatten().copied().collect()
    }

    // port of board.ts:getAdjacentCells
    pub fn get_adjacent_cells(&self, cell_x: i32, cell_y: i32, includes_center: bool) -> Vec<Cell> {
        let mut cells = vec![];
        for y in cell_y - 1..cell_y + 2 {
            for x in cell_x - 1..cell_x + 2 {
                if x == cell_x && y == cell_y && !includes_center {
                    continue;
                }
                if self.is_on_board(x, y) {
                    cells.push(self.cell(x, y));
                }
            }
        }
        cells
    }

    // port of board.ts:getOuterRangeCells (range is a JS number)
    pub fn get_outer_range_cells(&self, cell_x: i32, cell_y: i32, range: f64, includes_center: bool) -> Vec<Cell> {
        let mut cells = vec![];
        let (cx, cy) = (cell_x as f64, cell_y as f64);
        let mut y = cy - range;
        while y <= cy + range {
            let mut x = cx - range;
            while x <= cx + range {
                let skip = x == cx && y == cy && !includes_center;
                if !skip && x.fract() == 0.0 && y.fract() == 0.0 && self.is_on_board(x as i32, y as i32) {
                    cells.push(self.cell(x as i32, y as i32));
                }
                x += 1.0;
            }
            y += 1.0;
        }
        cells
    }

    // port of board.ts:getCellsInRange
    pub fn get_cells_in_range(&self, cell_x: i32, cell_y: i32, range: f64, includes_center: bool) -> Vec<Cell> {
        let mut cells = vec![];
        let range = js::floor(range.abs());
        for y in 0..self.rows {
            for x in 0..self.columns {
                if x == cell_x && y == cell_y && !includes_center {
                    continue;
                }
                let distance = distance_c(cell_x, cell_y, x, y) as f64;
                if self.is_on_board(x, y) && distance <= range {
                    cells.push(self.cell(x, y));
                }
            }
        }
        cells
    }

    // port of board.ts:getCellsInRow
    pub fn get_cells_in_row(&self, y: i32) -> Vec<Cell> {
        let mut cells = vec![];
        for x in 0..self.columns {
            if self.is_on_board(x, y) {
                cells.push(self.cell(x, y));
            }
        }
        cells
    }

    // port of board.ts:getCellsInRadius
    pub fn get_cells_in_radius(&self, cell_x: i32, cell_y: i32, radius: f64, includes_center: bool) -> Vec<Cell> {
        let mut cells = vec![];
        let radius = js::floor(radius.abs()) + 0.5;
        let radius_squared = radius * radius;
        for y in 0..self.rows {
            for x in 0..self.columns {
                if x == cell_x && y == cell_y && !includes_center {
                    continue;
                }
                let dy = (cell_y - y) as f64;
                let dx = (cell_x - x) as f64;
                let distance_squared = dy * dy + dx * dx;
                if self.is_on_board(x, y) && distance_squared < radius_squared {
                    cells.push(self.cell(x, y));
                }
            }
        }
        cells
    }

    // port of board.ts:getAllPokemonCoordinates
    pub fn get_all_pokemon_coordinates(&self) -> Vec<(i32, i32)> {
        self.for_each_cell().into_iter().filter(|c| c.value.is_some()).map(|c| (c.x, c.y)).collect()
    }

    // port of board.ts:getCellsBetween (supercover line)
    pub fn get_cells_between(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Cell> {
        let mut cells = vec![];
        if self.is_on_board(x0, y0) {
            cells.push(self.cell(x0, y0));
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let nx = dx.abs();
        let ny = dy.abs();
        let sign_x = dx.signum();
        let sign_y = dy.signum();
        let (mut x, mut y) = (x0, y0);
        let (mut ix, mut iy) = (0, 0);
        while ix < nx || iy < ny {
            let decision = (1 + 2 * ix) * ny - (1 + 2 * iy) * nx;
            if decision == 0 {
                x += sign_x;
                y += sign_y;
                ix += 1;
                iy += 1;
            } else if decision < 0 {
                x += sign_x;
                ix += 1;
            } else {
                y += sign_y;
                iy += 1;
            }
            if self.is_on_board(x, y) {
                cells.push(self.cell(x, y));
            }
        }
        cells
    }

    /// port of board.ts:getCellsBetween with JS-number end coordinates (x1/y1 may be fractional;
    /// the walked cells stay integral because x0/y0 are positions)
    pub fn get_cells_between_f(&self, x0: i32, y0: i32, x1: f64, y1: f64) -> Vec<Cell> {
        let mut cells = vec![];
        if self.is_on_board(x0, y0) {
            cells.push(self.cell(x0, y0));
        }
        let dx = x1 - x0 as f64;
        let dy = y1 - y0 as f64;
        let nx = js::abs(dx);
        let ny = js::abs(dy);
        let sign_x = js::sign(dx) as i32;
        let sign_y = js::sign(dy) as i32;
        let (mut x, mut y) = (x0, y0);
        let (mut ix, mut iy) = (0.0f64, 0.0f64);
        while ix < nx || iy < ny {
            let decision = (1.0 + 2.0 * ix) * ny - (1.0 + 2.0 * iy) * nx;
            if decision == 0.0 {
                x += sign_x;
                y += sign_y;
                ix += 1.0;
                iy += 1.0;
            } else if decision < 0.0 {
                x += sign_x;
                ix += 1.0;
            } else {
                y += sign_y;
                iy += 1.0;
            }
            if self.is_on_board(x, y) {
                cells.push(self.cell(x, y));
            }
        }
        cells
    }

    // port of board.ts:getTeleportationCell (boardSide: None = both sides)
    pub fn get_teleportation_cell(&self, x: i32, y: i32, board_side: Option<Team>) -> Option<Cell> {
        let blue = [(0, 0), (self.columns - 1, 0)];
        let red = [(0, self.rows - 1), (self.columns - 1, self.rows - 1)];
        let corners: Vec<(i32, i32)> = match board_side {
            Some(Team::BLUE_TEAM) => blue.to_vec(),
            Some(Team::RED_TEAM) => red.to_vec(),
            None => blue.iter().chain(red.iter()).copied().collect(),
        };
        let mut candidates = vec![];
        for (cx, cy) in corners {
            for cell in self.get_cells_between(x, y, cx, cy) {
                if cell.value.is_none() {
                    candidates.push(cell);
                }
            }
        }
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|c| -distance_c(x, y, c.x, c.y));
        Some(candidates[0])
    }

    // port of board.ts:getSafePlaceAwayFrom
    pub fn get_safe_place_away_from(&self, origin_x: i32, origin_y: i32, specific_side: Option<Team>, max_distance: Option<f64>) -> Option<DistCell> {
        let mut candidates = vec![];
        for c in self.for_each_cell() {
            if c.value.is_none() {
                let ok = match specific_side {
                    None => true,
                    Some(Team::BLUE_TEAM) => (c.y as f64) < self.rows as f64 / 2.0,
                    Some(Team::RED_TEAM) => (c.y as f64) >= self.rows as f64 / 2.0,
                };
                if ok {
                    candidates.push(DistCell { x: c.x, y: c.y, distance: distance_m(c.x, c.y, origin_x, origin_y) });
                }
            }
        }
        let mut candidates: Vec<DistCell> = candidates.into_iter().filter(|c| max_distance.map(|m| distance_c(c.x, c.y, origin_x, origin_y) as f64 <= m).unwrap_or(true)).collect();
        candidates.sort_by_key(|c| -c.distance);
        candidates.first().copied()
    }

    // port of board.ts:getLineEnd — projects a ray toward the target; the endpoint can lie outside the board
    pub fn get_line_end(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> (i32, i32) {
        let angle_to_target = js::atan2((y1 - y0) as f64, (x1 - x0) as f64);
        let distance = 12.0; // sufficiently large to cover the whole board in diagonal
        (js::round(x0 as f64 + distance * js::cos(angle_to_target)) as i32, js::round(y0 as f64 + distance * js::sin(angle_to_target)) as i32)
    }

    // port of board.ts:getBestLine — the line from (x, y) to an outward-facing edge with the most matching cells
    pub fn get_best_line(&self, x: i32, y: i32, matches: impl Fn(&Cell) -> bool, preferred: Option<&dyn Fn(&Cell) -> bool>) -> Vec<Cell> {
        let mut best_line: Vec<Cell> = vec![];
        let mut best_count = 0;
        let mut best_has_preferred = false;
        for end in self.for_each_cell() {
            let (end_x, end_y) = (end.x, end.y);
            let is_outward_edge =
                (end_x == 0 && end_x < x) || (end_x == self.columns - 1 && end_x > x) || (end_y == 0 && end_y < y) || (end_y == self.rows - 1 && end_y > y);
            if !is_outward_edge {
                continue;
            }
            let line = self.get_cells_between(x, y, end_x, end_y);
            let matching: Vec<&Cell> = line.iter().filter(|c| matches(c)).collect();
            let has_preferred = preferred.map(|p| matching.iter().any(|c| p(c))).unwrap_or(false);
            if matching.len() > best_count || (matching.len() == best_count && has_preferred && !best_has_preferred) {
                best_count = matching.len();
                best_has_preferred = has_preferred;
                best_line = line;
            }
        }
        best_line
    }

    // port of board.ts:getClosestAvailablePlace
    pub fn get_closest_available_place(&self, target_x: i32, target_y: i32) -> Option<DistCell> {
        self.get_closest_available_place_excluding(target_x, target_y, &[])
    }

    // port of board.ts:getClosestAvailablePlace(targetX, targetY, excludingCells)
    pub fn get_closest_available_place_excluding(&self, target_x: i32, target_y: i32, excluding_cells: &[(i32, i32)]) -> Option<DistCell> {
        let mut candidates: Vec<DistCell> = self
            .for_each_cell()
            .into_iter()
            .filter(|c| c.value.is_none() && !excluding_cells.iter().any(|e| e.0 == c.x && e.1 == c.y))
            .map(|c| DistCell { x: c.x, y: c.y, distance: distance_m(c.x, c.y, target_x, target_y) })
            .collect();
        candidates.sort_by_key(|c| c.distance);
        candidates.first().copied()
    }

    // port of board.ts:getKnockBackPlace
    pub fn get_knock_back_place(&self, x: i32, y: i32, knock_back_orientation: Orientation) -> Option<(i32, i32)> {
        for o in orientation_knockback(knock_back_orientation) {
            let (dx, dy) = orientation_vector(*o);
            let (nx, ny) = (x + dx, y + dy);
            if self.is_on_board(nx, ny) && self.get_entity_on_cell(nx, ny).is_none() {
                return Some((nx, ny));
            }
        }
        None
    }
}

// port of board.ts:setEntityOnCell
pub fn set_entity_on_cell(sim: &mut Simulation, x: i32, y: i32, entity: Option<Eid>) {
    if !sim.board.is_on_board(x, y) {
        return;
    }
    let index = (sim.board.columns * y + x) as usize;
    sim.board.cells[index] = entity;
    if let Some(e) = entity {
        if !(sim[e].position_x == x && sim[e].position_y == y) {
            let prev = (sim[e].position_y * sim.board.columns + sim[e].position_x) as usize;
            // effects on previous cell are lost by moving out of board effect
            if let Some(effects) = sim.board.board_effects.get(prev) {
                for eff in effects.values() {
                    sim[e].effects.delete(eff);
                }
            }
            sim[e].position_x = x;
            sim[e].position_y = y;
            for eff in sim.board.board_effects[index].values() {
                if !sim[e].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS) {
                    sim[e].effects.add(eff);
                }
            }
        }
    }
}

// port of board.ts:swapCells
pub fn swap_cells(sim: &mut Simulation, x0: i32, y0: i32, x1: i32, y1: i32) {
    let entity0 = sim.board.get_entity_on_cell(x0, y0);
    let entity1 = sim.board.get_entity_on_cell(x1, y1);
    set_entity_on_cell(sim, x1, y1, entity0);
    set_entity_on_cell(sim, x0, y0, entity1);
    if let Some(e0) = entity0 {
        for effect in e0.get_effects(sim, crate::effects::HookKind::OnMove) {
            effect.on_move(sim, e0, x0, y0, x1, y1);
        }
    }
    if let Some(e1) = entity1 {
        for effect in e1.get_effects(sim, crate::effects::HookKind::OnMove) {
            effect.on_move(sim, e1, x1, y1, x0, y0);
        }
    }
}

// port of board.ts:find
pub fn find(sim: &Simulation, predicate: impl Fn(i32, i32, Eid) -> bool) -> Option<Eid> {
    for y in 0..sim.board.rows {
        for x in 0..sim.board.columns {
            if let Some(c) = sim.board.cells[(sim.board.columns * y + x) as usize] {
                if predicate(x, y, c) {
                    return Some(c);
                }
            }
        }
    }
    None
}

// port of board.ts:orientation (pokemon is read for confusion, which can consume RNG).
// v7 dropped the `target` argument; it is kept here (unused) for call-site compatibility.
pub fn orientation(sim: &mut Simulation, x0: i32, y0: i32, x1: i32, y1: i32, pokemon: Eid, _target: Option<Eid>) -> Orientation {
    orientation_of(sim, x0, y0, x1, y1, Some(pokemon))
}

/// `board.orientation(x0, y0, x1, y1, { positionX, positionY })` for a non-entity origin (no status: no confusion draw)
pub fn orientation_of(sim: &mut Simulation, x0: i32, y0: i32, x1: i32, y1: i32, pokemon: Option<Eid>) -> Orientation {
    let dx = x1 - x0;
    let dy = y1 - y0;
    if dx > 0 {
        if dy == 0 {
            Orientation::RIGHT
        } else if dy < 0 {
            Orientation::DOWNRIGHT
        } else {
            Orientation::UPRIGHT
        }
    } else if dx == 0 {
        if dy == 0 {
            if pokemon.map(|p| sim[p].status.confusion).unwrap_or(false) {
                return pick_random_in(&mut sim.rng, &Orientation::ALL).unwrap();
            }
            Orientation::DOWNRIGHT
        } else if dy < 0 {
            Orientation::DOWN
        } else {
            Orientation::UP
        }
    } else if dy == 0 {
        Orientation::LEFT
    } else if dy < 0 {
        Orientation::DOWNLEFT
    } else {
        Orientation::UPLEFT
    }
}

// port of board.ts:getCellsInFront
pub fn get_cells_in_front(sim: &mut Simulation, pokemon: Eid, target: Eid, range: i32) -> Vec<Cell> {
    let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
    let o = orientation(sim, px, py, tx, ty, pokemon, Some(target));
    sim[pokemon].orientation = o;
    let i = orientation_array_index(o);
    let orientations = [o, ORIENTATION_ARRAY[(i + 1) % 8], ORIENTATION_ARRAY[(i + 7) % 8]];
    let mut cells_xy: Vec<(i32, i32)> = vec![];
    let mut prev_cells = vec![(px, py)];
    for _r in 1..=range {
        let mut next_cells = vec![];
        for o in orientations {
            let (vx, vy) = orientation_vector(o);
            for cell in &prev_cells {
                let (x, y) = (cell.0 + vx, cell.1 + vy);
                if !cells_xy.contains(&(x, y)) {
                    cells_xy.push((x, y));
                }
                next_cells.push((x, y));
            }
        }
        prev_cells = next_cells;
    }
    cells_xy.into_iter().filter(|(x, y)| sim.board.is_on_board(*x, *y)).map(|(x, y)| sim.board.cell(x, y)).collect()
}

// port of board.ts:getFlyAwayCell
pub fn get_fly_away_cell(sim: &mut Simulation, entity: Eid) -> Option<FlyAwayCell> {
    let team = sim[entity].team;
    let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].hp > 0.0 && sim[*e].team != team).collect();
    if enemies.is_empty() {
        return None;
    }
    let (ex, ey, erange) = (sim[entity].position_x, sim[entity].position_y, sim[entity].range);
    // Step 1-2: unoccupied cells beyond the entity's attack range
    let cells_beyond: Vec<Cell> =
        sim.board.for_each_cell().into_iter().filter(|c| c.value.is_none()).filter(|c| distance_c(c.x, c.y, ex, ey) as f64 > erange).collect();
    // Step 3: cells that have at least one enemy in range
    struct Cand {
        cell: Cell,
        target: Eid,
        threat: usize,
        distance: i32,
    }
    let mut cands = vec![];
    for cell in cells_beyond {
        let at_range: Vec<Eid> = enemies
            .iter()
            .copied()
            .filter(|en| sim[*en].hp > 0.0 && en.is_targettable(sim, entity) && distance_c(cell.x, cell.y, sim[*en].position_x, sim[*en].position_y) as f64 <= erange)
            .collect();
        if at_range.is_empty() {
            continue;
        }
        let mut target = at_range[0];
        for en in &at_range[1..] {
            let ep = sim[*en].hp / sim[*en].max_hp;
            let lp = sim[target].hp / sim[target].max_hp;
            if ep < lp {
                target = *en;
            }
        }
        let threat = enemies.iter().filter(|en| distance_c(cell.x, cell.y, sim[**en].position_x, sim[**en].position_y) as f64 <= sim[**en].range).count();
        cands.push(Cand { cell, target, threat, distance: distance_m(cell.x, cell.y, ex, ey) });
    }
    if cands.is_empty() {
        // fallback to getSafePlaceAwayFrom algorithm
        let tx = sim[entity].target_x;
        let ty = sim[entity].target_y;
        let safe = sim.board.get_safe_place_away_from(tx, ty, None, Some(erange))?;
        let target = sim.board_get_closest_enemy(safe.x, safe.y, team)?;
        return Some(FlyAwayCell { x: safe.x, y: safe.y, target });
    }
    let min_threat = cands.iter().map(|c| c.threat).min().unwrap();
    let safest: Vec<&Cand> = cands.iter().filter(|c| c.threat == min_threat).collect();
    let max_distance = safest.iter().map(|c| c.distance).max().unwrap();
    let farthest: Vec<&Cand> = safest.into_iter().filter(|c| c.distance == max_distance).collect();
    let sel = pick_random_in(&mut sim.rng, &farthest).unwrap();
    Some(FlyAwayCell { x: sel.cell.x, y: sel.cell.y, target: sel.target })
}

// port of board.ts:getFarthestTargetCoordinateAvailablePlace
pub fn get_farthest_target_coordinate_available_place(sim: &Simulation, pokemon: Eid, target_ally: bool) -> Option<TargetCell> {
    let mut max_target_distance = 0;
    let mut selected: Option<TargetCell> = None;
    let mut farthest_target: Option<Eid> = None;
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    for c in sim.board.for_each_cell() {
        let Some(entity) = c.value else { continue };
        if !entity.is_targettable_by(sim, pokemon, !target_ally, target_ally) {
            continue;
        }
        let target_distance = distance_m(px, py, sim[entity].position_x, sim[entity].position_y);
        if target_distance > max_target_distance {
            max_target_distance = target_distance;
            farthest_target = Some(entity);
            let mut max_cell_distance = 0;
            for cell in sim.board.get_adjacent_cells(c.x, c.y, false) {
                if sim.board.get_entity_on_cell(cell.x, cell.y).is_some() {
                    continue;
                }
                let cell_distance = distance_m(px, py, cell.x, cell.y);
                if cell_distance > max_cell_distance {
                    max_cell_distance = cell_distance;
                    selected = Some(TargetCell { x: cell.x, y: cell.y, distance: cell_distance, target: entity });
                }
            }
        }
    }
    if selected.is_none() {
        if let Some(ft) = farthest_target {
            // no adjacent free cells around farthest targets, fallback to closest free cell of farthest target
            if let Some(free) = sim.board.get_closest_available_place(sim[ft].position_x, sim[ft].position_y) {
                selected = Some(TargetCell { x: free.x, y: free.y, distance: free.distance, target: ft });
            }
        }
    }
    selected
}

// port of board.ts:addBoardEffect
pub fn add_board_effect(sim: &mut Simulation, x: i32, y: i32, effect: EffectEnum) {
    let idx = (y * sim.board.columns + x) as usize;
    if let Some(e) = sim.board.get_entity_on_cell(x, y) {
        if !sim[e].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS) {
            sim[e].effects.add(effect);
        }
    }
    if !sim.board.board_effects[idx].has(effect) {
        sim.board.board_effects[idx].add(effect);
        // room.broadcast(BOARD_EVENT) dropped (visual)
    }
}

// port of board.ts:clearBoardEffect
pub fn clear_board_effect(sim: &mut Simulation, x: i32, y: i32, effect_to_clear: Option<EffectEnum>) {
    let idx = (y * sim.board.columns + x) as usize;
    let entity = sim.board.get_entity_on_cell(x, y);
    match effect_to_clear {
        Some(eff) => {
            sim.board.board_effects[idx].delete(eff);
            if let Some(e) = entity {
                sim[e].effects.delete(eff);
            }
        }
        None => {
            if let Some(e) = entity {
                for eff in sim.board.board_effects[idx].values() {
                    sim[e].effects.delete(eff);
                }
            }
            sim.board.board_effects[idx].clear();
        }
    }
}

// port of board.ts:getFallenAlliesCount
pub fn get_fallen_allies_count(sim: &Simulation, pokemon: Eid) -> f64 {
    let team = sim[pokemon].team;
    let alive = sim.board.cells.iter().flatten().filter(|p| sim[**p].team == team).count();
    let meter = if team == Team::BLUE_TEAM { sim.blue_dps_meter_size } else { sim.red_dps_meter_size };
    meter as f64 - alive as f64
}

impl Simulation {
    // port of board.ts:getClosestEnemy
    pub fn board_get_closest_enemy(&self, position_x: i32, position_y: i32, enemy_team: Team) -> Option<Eid> {
        let mut v: Vec<Eid> =
            self.board.cells.iter().flatten().copied().filter(|e| self[*e].team == enemy_team && self[*e].hp > 0.0 && !self[*e].status.resurrecting).collect();
        v.sort_by_key(|e| distance_c(self[*e].position_x, self[*e].position_y, position_x, position_y));
        v.first().copied()
    }

    // port of board.ts:getClosestEnemies
    pub fn board_get_closest_enemies(&self, position_x: i32, position_y: i32, enemy_team: Team) -> Vec<Eid> {
        let mut v: Vec<Eid> = self.board.cells.iter().flatten().copied().filter(|e| self[*e].team == enemy_team && self[*e].hp > 0.0).collect();
        v.sort_by_key(|e| distance_c(self[*e].position_x, self[*e].position_y, position_x, position_y));
        v
    }

    // port of board.ts:getClosestAlly
    pub fn board_get_closest_ally(&self, position_x: i32, position_y: i32, ally_team: Team, exclude: Option<Eid>) -> Option<Eid> {
        let mut v: Vec<Eid> = self.board.cells.iter().flatten().copied().filter(|e| self[*e].team == ally_team && self[*e].hp > 0.0 && Some(*e) != exclude).collect();
        v.sort_by_key(|e| distance_c(self[*e].position_x, self[*e].position_y, position_x, position_y));
        v.first().copied()
    }
}

// port of board.ts:effectInOrientation (target: an entity, or a fixed orientation)
pub fn effect_in_orientation(sim: &mut Simulation, pokemon: Eid, target: Result<Eid, Orientation>, max_range: Option<i32>, mut effect: impl FnMut(&mut Simulation, Cell)) {
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    let o = match target {
        Err(o) => o,
        Ok(t) => {
            let (tx, ty) = (sim[t].position_x, sim[t].position_y);
            orientation(sim, px, py, tx, ty, pokemon, Some(t))
        }
    };
    let mut targets_hit = 0;
    let mut apply = |sim: &mut Simulation, x: i32, y: i32| {
        // upstream reads pokemon.positionX/Y and team live on every call
        if let Some(m) = max_range {
            if distance_c(x, y, sim[pokemon].position_x, sim[pokemon].position_y) > m {
                return;
            }
        }
        let value = sim.board.get_entity_on_cell(x, y);
        if let Some(v) = value {
            if sim[v].team != sim[pokemon].team {
                targets_hit += 1;
            }
        }
        effect(sim, Cell { x, y, value });
    };
    let (rows, cols) = (sim.board.rows, sim.board.columns);
    match o {
        Orientation::UP => {
            for y in py + 1..rows {
                apply(sim, sim[pokemon].position_x, y);
            }
        }
        Orientation::UPRIGHT => {
            let (mut x, mut y) = (px + 1, py + 1);
            while x < cols && y < rows {
                apply(sim, x, y);
                x += 1;
                y += 1;
            }
        }
        Orientation::RIGHT => {
            for x in px + 1..cols {
                apply(sim, x, sim[pokemon].position_y);
            }
        }
        Orientation::DOWNRIGHT => {
            let (mut x, mut y) = (px + 1, py - 1);
            while x < cols && y >= 0 {
                apply(sim, x, y);
                x += 1;
                y -= 1;
            }
        }
        Orientation::DOWN => {
            let mut y = py - 1;
            while y >= 0 {
                apply(sim, sim[pokemon].position_x, y);
                y -= 1;
            }
        }
        Orientation::DOWNLEFT => {
            let (mut x, mut y) = (px - 1, py - 1);
            while x >= 0 && y >= 0 {
                apply(sim, x, y);
                x -= 1;
                y -= 1;
            }
        }
        Orientation::LEFT => {
            let mut x = px - 1;
            while x >= 0 {
                apply(sim, x, sim[pokemon].position_y);
                x -= 1;
            }
        }
        Orientation::UPLEFT => {
            let (mut x, mut y) = (px - 1, py + 1);
            while x >= 0 && y < rows {
                apply(sim, x, y);
                x -= 1;
                y += 1;
            }
        }
    }
    drop(apply);
    if let Ok(t) = target {
        if targets_hit == 0 {
            // should at least touch the original target
            let (tx, ty) = (sim[t].position_x, sim[t].position_y);
            effect(sim, Cell { x: tx, y: ty, value: Some(t) });
        }
    }
}

// port of board.ts:effectInLine (returns `{ finalX, finalY }`)
pub fn effect_in_line(sim: &mut Simulation, pokemon: Eid, target: Eid, mut effect: impl FnMut(&mut Simulation, Cell)) -> (i32, i32) {
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    let (tx, ty) = (sim[target].position_x, sim[target].position_y);
    let (final_x, final_y) = sim.board.get_line_end(px, py, tx, ty);
    let cells = sim.board.get_cells_between(px, py, final_x, final_y);
    for cell in cells {
        effect(sim, cell);
    }
    (final_x, final_y)
}

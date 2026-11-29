//! port of utils/pathfind.ts (A* with Chebyshev heuristic, insertion-order stable sort).

#[cfg(test)]
#[derive(Clone, Copy)]
struct Node {
    x: i32,
    y: i32,
    g: f64,
    f: f64,
    parent: Option<usize>, // index into the node arena
}

const ROWS: i32 = 6;
const COLS: i32 = 8;

// port of utils/pathfind.ts:getHeuristic
fn get_heuristic(ax: i32, ay: i32, bx: i32, by: i32) -> f64 {
    (bx - ax).abs().max((by - ay).abs()) as f64
}

const DIRECTIONS: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)];

/// Board occupancy shared by all A* queries in one movement decision.
#[derive(Default)]
pub(crate) struct Occupancy(u64);

impl Occupancy {
    pub(crate) fn insert(&mut self, x: i32, y: i32) {
        if (0..COLS).contains(&x) && (0..ROWS).contains(&y) {
            self.0 |= 1 << (y * COLS + x);
        }
    }

    fn from_coordinates(coords: &[(i32, i32)]) -> Self {
        let mut grid = Self::default();
        for &(x, y) in coords {
            grid.insert(x, y);
        }
        grid
    }

    pub(crate) fn next_step(&self, start: (i32, i32), goals: impl Iterator<Item = (i32, i32)>) -> Option<(i32, i32)> {
        let mut shortest = usize::MAX;
        let mut next = None;
        for goal in goals {
            // Each step changes each axis by at most one. Equal lengths keep the earlier goal.
            let lower_bound = start.0.abs_diff(goal.0).max(start.1.abs_diff(goal.1)) as usize;
            if lower_bound >= shortest {
                continue;
            }
            if let Some((len, first)) = path_len_first(self, start, goal) {
                if len < shortest {
                    shortest = len;
                    next = Some(first);
                    if len == 1 {
                        break;
                    }
                }
            }
        }
        next
    }
}

// port of utils/pathfind.ts:findPath
pub fn find_path(pokemon_coordinates: &[(i32, i32)], start: (i32, i32), goal: (i32, i32)) -> Vec<(i32, i32)> {
    let mut path = vec![];
    search(&Occupancy::from_coordinates(pokemon_coordinates), start, goal, |arena, goal_i| {
        let mut node = Some(goal_i);
        while let Some(n) = node {
            let nd = arena[n as usize];
            if !(nd.x == start.0 && nd.y == start.1) {
                path.insert(0, (nd.x, nd.y));
            }
            node = nd.parent;
        }
    });
    path
}

/// `findPath(...)` reduced to what `MovingState.move` reads: `(path.length, path[0])`, or None when
/// the path is empty. Same search, without building the path.
pub fn find_path_len_first(pokemon_coordinates: &[(i32, i32)], start: (i32, i32), goal: (i32, i32)) -> Option<(usize, (i32, i32))> {
    path_len_first(&Occupancy::from_coordinates(pokemon_coordinates), start, goal)
}

fn path_len_first(occupancy: &Occupancy, start: (i32, i32), goal: (i32, i32)) -> Option<(usize, (i32, i32))> {
    let mut out = None;
    search(occupancy, start, goal, |arena, goal_i| {
        let mut len = 0usize;
        let mut first = (0, 0);
        let mut node = Some(goal_i);
        while let Some(n) = node {
            let nd = arena[n as usize];
            if !(nd.x == start.0 && nd.y == start.1) {
                len += 1;
                first = (nd.x, nd.y); // the last one met walking back = path[0]
            }
            node = nd.parent;
        }
        if len > 0 {
            out = Some((len, first));
        }
    });
    out
}

#[derive(Clone, Copy)]
struct SNode {
    x: i32,
    y: i32,
    g: f64,
    parent: Option<u32>,
}

thread_local! {
    static ARENA: std::cell::RefCell<(Vec<SNode>, std::collections::BinaryHeap<std::cmp::Reverse<(u64, u32)>>)> =
        std::cell::RefCell::new((Vec::with_capacity(256), std::collections::BinaryHeap::with_capacity(256)));
}

/// The upstream A* exactly, with its open list kept as a heap. Upstream sorts the open list stably
/// by `f` before every `shift()`; by induction that list is always ordered by (f, insertion index),
/// so the shifted node is the minimum of (f, insertion index) — which is what the heap pops (f >= 0,
/// so the IEEE bit pattern orders like the value). Upstream's `openList.find(same cell)` returns the
/// open node of that cell with the lowest f; a node is only ever pushed on a cell when its f is below
/// every open node of that cell, and a cell is closed as soon as any of its nodes is shifted, so for an
/// unclosed cell that lowest f is the f of the most recent push there (`best`). Calls `found` with the
/// goal node when the search reaches it.
fn search(occupancy: &Occupancy, start: (i32, i32), goal: (i32, i32), found: impl FnOnce(&[SNode], u32)) {
    // The upstream search permits entering an occupied goal.
    let mut blocked = occupancy.0;
    if (0..COLS).contains(&goal.0) && (0..ROWS).contains(&goal.1) {
        blocked &= !(1 << (goal.1 * COLS + goal.0));
    }
    let mut closed = [[false; COLS as usize]; ROWS as usize];
    let mut best = [[f64::INFINITY; COLS as usize]; ROWS as usize];
    ARENA.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (arena, open) = &mut *guard;
        arena.clear();
        open.clear();
        let f0 = 0.0 + get_heuristic(start.0, start.1, goal.0, goal.1);
        arena.push(SNode { x: start.0, y: start.1, g: 0.0, parent: None });
        open.push(std::cmp::Reverse((f0.to_bits(), 0)));
        if start.0 >= 0 && start.0 < COLS && start.1 >= 0 && start.1 < ROWS {
            best[start.1 as usize][start.0 as usize] = f0;
        }
        while let Some(std::cmp::Reverse((_, current_i))) = open.pop() {
            let current = arena[current_i as usize];
            if current.x >= 0 && current.x < COLS && current.y >= 0 && current.y < ROWS {
                closed[current.y as usize][current.x as usize] = true;
            }
            if current.x == goal.0 && current.y == goal.1 {
                found(arena, current_i);
                return;
            }
            for (dx, dy) in DIRECTIONS {
                let x = current.x + dx;
                let y = current.y + dy;
                if !(x >= 0 && x < COLS && y >= 0 && y < ROWS) || blocked & (1 << (y * COLS + x)) != 0 {
                    continue;
                }
                if closed[y as usize][x as usize] {
                    continue;
                }
                let g = current.g + if x != current.x && y != current.y { std::f64::consts::SQRT_2 } else { 1.0 };
                let h = get_heuristic(x, y, goal.0, goal.1);
                let f = g + h;
                if f >= best[y as usize][x as usize] {
                    continue;
                }
                best[y as usize][x as usize] = f;
                let idx = arena.len() as u32;
                arena.push(SNode { x, y, g, parent: Some(current_i) });
                open.push(std::cmp::Reverse((f.to_bits(), idx)));
            }
        }
    });
}

/// The literal upstream algorithm (sorted open list), kept to cross-check `search` in tests.
#[cfg(test)]
fn find_path_reference(pokemon_coordinates: &[(i32, i32)], start: (i32, i32), goal: (i32, i32)) -> Vec<(i32, i32)> {
    let mut grid = [[0u8; COLS as usize]; ROWS as usize];
    for &(x, y) in pokemon_coordinates {
        if y >= 0 && y < ROWS && x >= 0 && x < COLS && !(x == goal.0 && y == goal.1) {
            grid[y as usize][x as usize] = 1;
        }
    }
    let mut arena: Vec<Node> = vec![Node { x: start.0, y: start.1, g: 0.0, f: 0.0 + get_heuristic(start.0, start.1, goal.0, goal.1), parent: None }];
    let mut open: Vec<usize> = vec![0];
    let mut closed = [[false; COLS as usize]; ROWS as usize];
    while !open.is_empty() {
        open.sort_by(|a, b| arena[*a].f.partial_cmp(&arena[*b].f).unwrap_or(std::cmp::Ordering::Equal));
        let current_i = open.remove(0);
        let current = arena[current_i];
        if current.x >= 0 && current.x < COLS && current.y >= 0 && current.y < ROWS {
            closed[current.y as usize][current.x as usize] = true;
        }
        if current.x == goal.0 && current.y == goal.1 {
            let mut path = vec![];
            let mut node = Some(current_i);
            while let Some(n) = node {
                let nd = arena[n];
                if !(nd.x == start.0 && nd.y == start.1) {
                    path.insert(0, (nd.x, nd.y));
                }
                node = nd.parent;
            }
            return path;
        }
        for (dx, dy) in DIRECTIONS {
            let x = current.x + dx;
            let y = current.y + dy;
            if !(x >= 0 && x < COLS && y >= 0 && y < ROWS) || grid[y as usize][x as usize] == 1 {
                continue;
            }
            if closed[y as usize][x as usize] {
                continue;
            }
            let g = current.g + if x != current.x && y != current.y { std::f64::consts::SQRT_2 } else { 1.0 };
            let h = get_heuristic(x, y, goal.0, goal.1);
            let f = g + h;
            if let Some(&open_node) = open.iter().find(|&&n| arena[n].x == x && arena[n].y == y) {
                if f >= arena[open_node].f {
                    continue;
                }
            }
            arena.push(Node { x, y, g, f, parent: Some(current_i) });
            open.push(arena.len() - 1);
        }
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn straight_path() {
        let p = find_path(&[(0, 0)], (0, 0), (3, 0));
        assert_eq!(p, vec![(1, 0), (2, 0), (3, 0)]);
    }
    #[test]
    fn heap_search_equals_upstream_sorted_list() {
        // exhaustive-ish: random boards, every start/goal pair
        let mut seed: u64 = 12345;
        let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
        for _ in 0..400 {
            let n = (rnd() % 20) as usize;
            let coords: Vec<(i32, i32)> = (0..n).map(|_| ((rnd() % 8) as i32, (rnd() % 6) as i32)).collect();
            for sx in 0..8 { for sy in 0..6 { let gx = (rnd() % 8) as i32; let gy = (rnd() % 6) as i32;
                let a = find_path(&coords, (sx, sy), (gx, gy));
                let b = find_path_reference(&coords, (sx, sy), (gx, gy));
                assert_eq!(a, b, "coords {:?} start {:?} goal {:?}", coords, (sx, sy), (gx, gy));
                let c = find_path_len_first(&coords, (sx, sy), (gx, gy));
                assert_eq!(c, if b.is_empty() { None } else { Some((b.len(), b[0])) });
            }}
        }
    }
    #[test]
    fn shared_grid_keeps_first_shortest_goal() {
        for seed in 0..96u64 {
            let coords: Vec<_> = (0..48).filter(|i| (i * 37 + seed * 11) % 17 < seed % 15)
                .map(|i| ((i % 8) as i32, (i / 8) as i32)).collect();
            let grid = Occupancy::from_coordinates(&coords);
            let start = ((seed % 8) as i32, (seed % 6) as i32);
            let goals: Vec<_> = (0..48).map(|i| (i * 13 + seed) % 48)
                .map(|i| ((i % 8) as i32, (i / 8) as i32)).collect();
            for chunk in goals.chunks(6) {
                let expected = chunk.iter().map(|&goal| find_path_reference(&coords, start, goal))
                    .filter(|path| !path.is_empty()).min_by_key(Vec::len).map(|path| path[0]);
                assert_eq!(grid.next_step(start, chunk.iter().copied()), expected);
            }
        }
    }
    #[test]
    fn blocked_goal_is_reachable() {
        let p = find_path(&[(0, 0), (1, 1)], (0, 0), (1, 1));
        assert_eq!(p, vec![(1, 1)]);
    }
}

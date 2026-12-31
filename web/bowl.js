// The stands of a stadium. Its map is a plain table whose rows and columns lie in rings around
// the middle; here each ring is bent into an oval, so a table of blocks looks like the place
// it is of. Only geometry: what a block is and what picks it is told by `stands.js`.

/** The depth of a ring, in the units of the drawing. */
const DEPTH = 48;
// How long a cell is along its ring, by its depth, and the gap between two.
const LENGTH = 1.2;
const GAP = 4;
// Points a whole oval is measured with, and drawn with.
const FINE = 720;
const POINTS = 240;
// How much of the innermost oval the field takes: corners inside it.
const FIELD = 0.66;

const around = (rows, columns) => 2 * (rows + columns) - 4;
/** Which ring a cell is in, the outermost first, and its place in it, clockwise from the
 *  corner at the top left. */
export function placeIn(rows, columns, r, c) {
  const ring = Math.min(r, c, rows - 1 - r, columns - 1 - c);
  const [height, width] = [rows - 2 * ring, columns - 2 * ring];
  const [y, x] = [r - ring, c - ring];
  if (y === 0) return { ring, at: x };
  if (x === width - 1) return { ring, at: width - 1 + y };
  if (y === height - 1) return { ring, at: width + height - 2 + (width - 1 - x) };
  return { ring, at: 2 * width + height - 3 + (height - 1 - y) };
}
/** The part of a ring that `places` of it take, as a start and an end in turns from the top
 *  middle. Places that go over the first corner stay in one piece. */
export function spanOf(rows, columns, ring, places) {
  const [height, width] = [rows - 2 * ring, columns - 2 * ring];
  const count = around(height, width);
  const sorted = [...new Set(places)].sort((a, b) => a - b);
  // The widest gap is what they don't take: they begin after it.
  let first = sorted[0];
  let widest = sorted[0] + count - sorted[sorted.length - 1];
  for (let i = 1; i < sorted.length; i++) {
    if (sorted[i] - sorted[i - 1] > widest) [widest, first] = [sorted[i] - sorted[i - 1], sorted[i]];
  }
  const start = (first - width / 2) / count;
  return [start, start + (count - widest + 1) / count];
}
/** A point of an oval by how far along it is, in turns clockwise from the top. */
export function oval(a, b) {
  const lengths = [0];
  const point = (turn) => [a * Math.sin(turn * 2 * Math.PI), -b * Math.cos(turn * 2 * Math.PI)];
  for (let i = 1; i <= FINE; i++) {
    const [from, to] = [point((i - 1) / FINE), point(i / FINE)];
    lengths.push(lengths[i - 1] + Math.hypot(to[0] - from[0], to[1] - from[1]));
  }
  const total = lengths[FINE];
  const at = (turns) => {
    const wanted = (((turns % 1) + 1) % 1) * total;
    let [low, high] = [0, FINE];
    while (high - low > 1) {
      const middle = (low + high) >> 1;
      if (lengths[middle] <= wanted) low = middle;
      else high = middle;
    }
    return point((low + (wanted - lengths[low]) / (lengths[high] - lengths[low])) / FINE);
  };
  return { at, length: total };
}

/** The shapes of a map's cells: the one over the middle is the field, and those in the rings
 *  around it are stands. Other labels have no place in an oval and are left out. */
export function bowl({ rows, columns, cells }) {
  const over = (cell) =>
    cell.r <= (rows - 1) / 2 && cell.r + cell.h > (rows - 1) / 2 && cell.c <= (columns - 1) / 2 && cell.c + cell.w > (columns - 1) / 2;
  const middle = cells.find((cell) => cell.text && over(cell));
  const rings = middle
    ? Math.min(middle.r, middle.c, rows - middle.r - middle.h, columns - middle.c - middle.w)
    : Math.floor((Math.min(rows, columns) - 1) / 2);
  // As large as its outer ring needs, in the proportions of the table.
  const scale = (LENGTH * around(rows, columns)) / (2 * Math.PI * Math.hypot(columns / 2, rows / 2) * Math.SQRT1_2);
  const least = rings + 1.5;
  const a = Math.max((scale * columns) / 2, least) * DEPTH;
  const b = Math.max((scale * rows) / 2, least) * DEPTH;
  const ovals = Array.from({ length: rings * 2 }, (_, edge) => {
    // Each ring has an outer edge and an inner one.
    const inset = Math.floor((edge + 1) / 2) * DEPTH + (edge % 2 ? -GAP / 2 : GAP / 2);
    return oval(a - inset, b - inset);
  });
  const edge = (line, [from, to]) => {
    const gap = GAP / 2 / line.length;
    const steps = Math.max(2, Math.ceil((to - from) * POINTS));
    return Array.from({ length: steps + 1 }, (_, i) => line.at(from + gap + ((to - from - 2 * gap) * i) / steps));
  };
  const shapes = [];
  for (const cell of cells) {
    if (cell === middle || cell.text) continue;
    const taken = new Map();
    for (let r = cell.r; r < cell.r + cell.h; r++)
      for (let c = cell.c; c < cell.c + cell.w; c++) {
        const { ring, at } = placeIn(rows, columns, r, c);
        taken.set(ring, [...(taken.get(ring) || []), at]);
      }
    const outer = Math.min(...taken.keys());
    const inner = Math.min(Math.max(...taken.keys()), rings - 1);
    if (outer >= rings) continue;
    const spans = [outer, inner].map((ring) => spanOf(rows, columns, ring, taken.get(ring)));
    const line = [...edge(ovals[outer * 2], spans[0]), ...edge(ovals[inner * 2 + 1], spans[1]).reverse()];
    const centres = [ovals[outer * 2], ovals[inner * 2 + 1]].map((value, i) => value.at((spans[i][0] + spans[i][1]) / 2));
    shapes.push({
      cell,
      path: `M${line.map(([x, y]) => `${x.toFixed(1)} ${y.toFixed(1)}`).join("L")}Z`,
      x: (centres[0][0] + centres[1][0]) / 2,
      y: (centres[0][1] + centres[1][1]) / 2,
    });
  }
  const [inA, inB] = [a - rings * DEPTH, b - rings * DEPTH];
  const field = middle && { text: middle.text, width: 2 * inA * FIELD, height: 2 * inB * FIELD };
  return { width: 2 * a, height: 2 * b, shapes, field };
}

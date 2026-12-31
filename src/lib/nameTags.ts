// The name under each character (Batch 2.2): large enough to read on the screen it is on, one line so
// that it stays on the floor under the feet, and never into the plate of a neighbour.

export interface NameTag {
  text: string;
  /** In units of the drawing. */
  width: number;
  height: number;
  fontSize: number;
}

/** Wide enough per letter for the monospace face the plates are written in. */
const LETTER = 0.6;
const PAD = 3;

/** `pxPerUnit` is how large one unit of the drawing is on the screen. */
export function nameTags(
  characters: { sessionId: string; name: string; x: number; y: number }[],
  pxPerUnit: number,
): Map<string, NameTag> {
  // 10 px on the screen; the floor between two storeys takes no more than 10.5 units of letters.
  const fontSize = Math.min(10.5, Math.max(6.6, 10.05 / pxPerUnit));
  const height = fontSize * 1.18;
  const widthOf = (text: string) => text.length * fontSize * LETTER + PAD;
  const tags = new Map<string, NameTag>();
  for (const c of characters) {
    const nearest = Math.min(
      Infinity,
      ...characters.filter((o) => o !== c && o.y === c.y).map((o) => Math.abs(o.x - c.x)),
    );
    const allowed = nearest - 1.3;
    let text = c.name;
    if (widthOf(text) > allowed) {
      // Numbered names keep their number, which is what tells them apart; an alias keeps its start.
      const number = /(\d+)$/.exec(c.name)?.[1];
      const letters = Math.max(1, Math.floor((allowed - PAD) / (fontSize * LETTER)) - 1);
      text = number ?? `${c.name.slice(0, letters)}…`;
    }
    tags.set(c.sessionId, { text, width: widthOf(text), height, fontSize });
  }
  return tags;
}

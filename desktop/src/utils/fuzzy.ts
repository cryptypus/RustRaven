/**
 * Scores how well `query` matches `text`; higher is better and `undefined` is no match.
 * Every character must appear in order. Matches at word starts and in unbroken runs
 * score higher, and shorter texts win ties.
 */
export function fuzzyScore(query: string, text: string): number | undefined {
  const wanted = query.toLowerCase().replaceAll(/\s+/g, "");
  if (wanted === "") return 0;
  const lower = text.toLowerCase();
  const direct = lower.indexOf(query.trim().toLowerCase());
  if (direct >= 0) return 1000 - direct - text.length / 100 + (isWordStart(text, direct) ? 100 : 0);

  let score = 0;
  let position = -1;
  for (const character of wanted) {
    const next = lower.indexOf(character, position + 1);
    if (next < 0) return undefined;
    if (next === position + 1) score += 5;
    if (isWordStart(text, next)) score += 8;
    position = next;
  }
  return score - text.length / 100;
}

function isWordStart(text: string, index: number): boolean {
  return index === 0 || /[\s\-_.:\\/]/.test(text[index - 1] ?? "");
}

/** Matching items, best first. An empty query keeps the original order. */
export function fuzzyFilter<T>(query: string, items: T[], text: (item: T) => string): T[] {
  if (query.trim() === "") return items;
  return items
    .map((item) => ({ item, score: fuzzyScore(query, text(item)) }))
    .filter((entry): entry is { item: T; score: number } => entry.score !== undefined)
    .toSorted((a, b) => b.score - a.score)
    .map((entry) => entry.item);
}

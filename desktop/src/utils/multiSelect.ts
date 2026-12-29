/** How a click or key changes a selection, as everywhere in Windows. */
export type How = "only" | "toggle" | "range";

export const howOf = (event: { shiftKey: boolean; ctrlKey: boolean }): How =>
  event.shiftKey ? "range" : event.ctrlKey ? "toggle" : "only";

export interface Selection<K> {
  ids: ReadonlySet<K>;
  /** Where a range begins. */
  anchor: K | undefined;
}

/** `order` are all keys that can be selected, as they are shown. */
export function select<K>(
  { ids, anchor }: Selection<K>,
  order: K[],
  key: K,
  how: How,
): Selection<K> {
  const [from, to] = [anchor === undefined ? -1 : order.indexOf(anchor), order.indexOf(key)];
  if (how === "range" && from >= 0 && to >= 0) {
    return { ids: new Set(order.slice(Math.min(from, to), Math.max(from, to) + 1)), anchor };
  }
  const next = new Set(how === "toggle" ? ids : []);
  if (!next.delete(key)) next.add(key);
  return { ids: next, anchor: key };
}

import { type RefObject, useEffect } from "react";

const positions = new Map<string, number>();

/** Remembers how far an area was scrolled, because hidden tabs are not kept mounted. */
export function useScrollMemory(id: string, element: RefObject<HTMLElement | null>): number {
  useEffect(() => {
    const target = element.current;
    if (!target) return;
    target.scrollTo({ top: positions.get(id) ?? 0 });
    const save = () => positions.set(id, target.scrollTop);
    target.addEventListener("scroll", save, { passive: true });
    return () => target.removeEventListener("scroll", save);
  }, [id, element]);
  return positions.get(id) ?? 0;
}

import { type Key, type ReactNode, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useRememberedScroll } from "../hooks/useRememberedScroll";
import { useEvidenceViewMemory } from "./evidence/EvidenceViewMemory";

const DEFAULT_OVERSCAN_PX = 320;
const DEFAULT_WINDOW_THRESHOLD = 160;

interface VirtualListProps<T> {
  items: readonly T[];
  getKey: (item: T) => Key;
  getItemSize: number | ((item: T) => number);
  renderItem: (item: T, index: number) => ReactNode;
  className: string;
  ariaLabel: string;
  windowThreshold?: number;
  overscanPx?: number;
  scrollToKey?: Key;
}

interface ItemLayout {
  start: number;
  size: number;
}

/** Keeps large ledgers bounded while retaining ordinary document flow for small lists. */
export function VirtualList<T>({
  items,
  getKey,
  getItemSize,
  renderItem,
  className,
  ariaLabel,
  windowThreshold = DEFAULT_WINDOW_THRESHOLD,
  overscanPx = DEFAULT_OVERSCAN_PX,
  scrollToKey,
}: VirtualListProps<T>) {
  const memory = useEvidenceViewMemory();
  const revealedKey = useRef<Key | undefined>(
    memory?.has(`scroll.${ariaLabel}`) ? scrollToKey : undefined,
  );
  const viewportRef = useRef<HTMLUListElement>(null);
  useRememberedScroll(viewportRef, ariaLabel);
  const [viewport, setViewport] = useState({ height: 0, scrollTop: 0 });
  const [fontScale, setFontScale] = useState<number>();
  const windowed = items.length > windowThreshold;
  const { layout, totalSize } = useMemo(() => {
    let start = 0;
    const nextLayout = items.map((item) => {
      const size =
        (typeof getItemSize === "number" ? getItemSize : getItemSize(item)) * (fontScale ?? 1);
      const position = { start, size };
      start += size;
      return position;
    });
    return { layout: nextLayout, totalSize: start };
  }, [getItemSize, items, fontScale]);

  useLayoutEffect(() => {
    const element = viewportRef.current;
    const spacer = element?.firstElementChild;
    if (!windowed || !element || !spacer) return;
    const measure = () => {
      // The spacer is 1rem wide; row offsets must grow with the user's font size.
      setFontScale(Math.max(1, spacer.getBoundingClientRect().width / 16));
      setViewport({ height: element.clientHeight, scrollTop: element.scrollTop });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    observer.observe(spacer);
    return () => observer.disconnect();
  }, [windowed]);

  const liveLayout = useRef({ items, layout, getKey });
  liveLayout.current = { items, layout, getKey };
  useLayoutEffect(() => {
    const element = viewportRef.current;
    if (!element || !memory || (windowed && !fontScale)) return;
    const saved = memory.get(`anchor.${ariaLabel}`) as { key: Key; offset: number } | undefined;
    if (saved) {
      const index = items.findIndex((item) => getKey(item) === saved.key);
      if (index >= 0) {
        element.scrollTop = layout[index].start + saved.offset;
        setViewport({ height: element.clientHeight, scrollTop: element.scrollTop });
      }
    }
    const save = () => {
      const { items, layout, getKey } = liveLayout.current;
      const index = layout.findIndex((item) => item.start + item.size > element.scrollTop);
      if (index >= 0)
        memory.set(`anchor.${ariaLabel}`, {
          key: getKey(items[index]),
          offset: element.scrollTop - layout[index].start,
        });
    };
    element.addEventListener("scroll", save);
    return () => element.removeEventListener("scroll", save);
  }, [ariaLabel, memory, windowed, fontScale]);

  const targetIndex =
    scrollToKey === undefined ? -1 : items.findIndex((item) => getKey(item) === scrollToKey);
  const targetStart = layout[targetIndex]?.start;
  useLayoutEffect(() => {
    const element = viewportRef.current;
    if (scrollToKey === undefined) revealedKey.current = undefined;
    if (
      !element ||
      (windowed && !fontScale) ||
      targetIndex < 0 ||
      revealedKey.current === scrollToKey
    )
      return;
    // New live records can change the index without changing the user's selection.
    revealedKey.current = scrollToKey;
    if (windowed && targetStart !== undefined) {
      element.scrollTop = Math.max(0, targetStart - element.clientHeight / 3);
      setViewport({ height: element.clientHeight, scrollTop: element.scrollTop });
    } else element.children[targetIndex]?.scrollIntoView?.({ block: "nearest" });
  }, [scrollToKey, targetIndex, targetStart, windowed, fontScale]);

  if (!windowed) {
    return (
      <ul ref={viewportRef} className={className} aria-label={ariaLabel}>
        {items.map((item, index) => (
          <li key={getKey(item)}>{renderItem(item, index)}</li>
        ))}
      </ul>
    );
  }

  const range = visibleRange(layout, viewport.scrollTop, viewport.height, overscanPx);
  return (
    <ul
      ref={viewportRef}
      className={`${className} virtual-list-window`}
      aria-label={ariaLabel}
      onScroll={(event) => {
        const scrollTop = event.currentTarget.scrollTop;
        setViewport((current) => ({
          ...current,
          scrollTop,
        }));
      }}
    >
      <li className="virtual-list-space" style={{ height: totalSize }} aria-hidden="true" />
      {items.slice(range.start, range.end).map((item, relativeIndex) => {
        const index = range.start + relativeIndex;
        const position = layout[index];
        return (
          <li
            key={getKey(item)}
            className="virtual-list-row"
            style={{ height: position.size, transform: `translateY(${position.start}px)` }}
          >
            {renderItem(item, index)}
          </li>
        );
      })}
    </ul>
  );
}

function visibleRange(
  layout: readonly ItemLayout[],
  scrollTop: number,
  viewportHeight: number,
  overscanPx: number,
): { start: number; end: number } {
  const minimum = Math.max(0, scrollTop - overscanPx);
  const maximum = scrollTop + viewportHeight + overscanPx;
  let start = 0;
  while (start < layout.length && layout[start].start + layout[start].size < minimum) start += 1;
  let end = start;
  while (end < layout.length && layout[end].start < maximum) end += 1;
  return { start, end };
}

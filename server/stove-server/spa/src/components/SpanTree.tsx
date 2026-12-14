import { useCallback, useEffect, useMemo } from "react";
import type { Span } from "../api/types";
import { useEvidenceNavigation } from "../hooks/useEvidenceNavigation";
import { getResultTone } from "../utils/result";
import { useRememberedState, useRevealTarget } from "./evidence/EvidenceViewMemory";
import { buildSpanTree, spanKey, visibleSpanRows } from "./span-tree/model";
import { SpanInspector } from "./span-tree/SpanInspector";
import { SpanTreeRow } from "./span-tree/SpanTreeRow";
import { VirtualList } from "./VirtualList";

interface SpanTreeProps {
  spans: Span[];
  traceId?: string;
}

type SpanSelection = { kind: "none" } | { kind: "span"; spanId: string };

export function SpanTree({ spans, traceId }: SpanTreeProps) {
  const [collapsedSpanIds, setCollapsedSpanIds] = useRememberedState<Set<string>>(
    `trace.${traceId ?? "all"}.collapsed`,
    new Set(),
  );
  const navigation = useEvidenceNavigation();
  const [selection, setSelection] = useRememberedState<SpanSelection>(
    `trace.${traceId ?? "all"}.selection`,
    { kind: "none" },
  );
  useRevealTarget(
    `trace.${traceId ?? "all"}.target`,
    navigation?.focus?.kind === "span" ? String(navigation.focus.id) : undefined,
    useCallback(() => setCollapsedSpanIds(new Set()), []),
  );
  const tree = useMemo(() => buildSpanTree(spans), [spans]);
  const rows = useMemo(() => visibleSpanRows(tree, collapsedSpanIds), [collapsedSpanIds, tree]);
  const { failed, neutral } = useMemo(() => {
    const totals = { failed: 0, neutral: 0, success: 0 };
    for (const span of spans) totals[getResultTone(span.status)]++;
    return totals;
  }, [spans]);

  const focus = navigation?.focus;
  let selectedSpan: Span | undefined;
  if (focus?.kind === "span") {
    selectedSpan = spans.find((span) => span.id === focus.id);
  } else if (!navigation && selection.kind === "span") {
    selectedSpan = spans.find((span) => spanKey(span) === selection.spanId);
  }

  useEffect(() => {
    if (selection.kind === "span" && !selectedSpan) setSelection({ kind: "none" });
  }, [selectedSpan, selection]);

  const toggleSpan = useCallback((spanId: string) => {
    setCollapsedSpanIds((current) => {
      const next = new Set(current);
      if (next.has(spanId)) next.delete(spanId);
      else next.add(spanId);
      return next;
    });
  }, []);
  const closeInspector = useCallback(() => {
    if (navigation) navigation.clear();
    else setSelection({ kind: "none" });
  }, [navigation]);

  function inspectSpan(span: Span) {
    if (navigation) navigation.select("span", span.id);
    else setSelection({ kind: "span", spanId: spanKey(span) });
  }

  if (spans.length === 0) {
    return (
      <div className="m-4 rounded-xl border border-dashed border-stove-border bg-stove-surface p-6 text-center text-sm text-[var(--stove-text-secondary)]">
        No spans recorded
      </div>
    );
  }

  return (
    <div className="span-tree-workbench">
      <VirtualList
        className="span-tree-list"
        ariaLabel="Recorded trace spans"
        items={rows}
        getKey={(row) => spanKey(row.span)}
        getItemSize={44}
        scrollToKey={selectedSpan ? spanKey(selectedSpan) : undefined}
        windowThreshold={120}
        renderItem={(row) => (
          <SpanTreeRow
            row={row}
            selected={row.span.id === selectedSpan?.id}
            onToggle={() => toggleSpan(spanKey(row.span))}
            onInspect={() => inspectSpan(row.span)}
          />
        )}
      />
      <footer className="span-tree-summary">
        <span>{spans.length} spans</span>
        {failed > 0 && <span className="text-[var(--stove-red)]">{failed} failed</span>}
        {neutral > 0 && <span>{neutral} unset</span>}
        {rows[0] && <span>root: {rows[0].span.operation_name}</span>}
      </footer>
      <SpanInspector span={selectedSpan} onClose={closeInspector} />
    </div>
  );
}

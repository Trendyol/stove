import type { Span } from "../../api/types";

export const spanKey = (span: Pick<Span, "trace_id" | "span_id">) =>
  `${span.trace_id}:${span.span_id}`;

interface SpanNode {
  span: Span;
  children: SpanNode[];
  visited: boolean;
}

export interface SpanTreeRowModel {
  span: Span;
  depth: number;
  hasChildren: boolean;
  collapsed: boolean;
}

export function buildSpanTree(spans: readonly Span[]): SpanTreeRowModel[] {
  const nodes = new Map<string, SpanNode>();
  for (const span of spans) {
    nodes.set(spanKey(span), { span, children: [], visited: false });
  }

  const roots: SpanNode[] = [];
  for (const node of nodes.values()) {
    const parentId = node.span.parent_span_id;
    const parent =
      parentId && parentId !== node.span.span_id
        ? nodes.get(`${node.span.trace_id}:${parentId}`)
        : undefined;
    if (parent) parent.children.push(node);
    else roots.push(node);
  }

  roots.sort(compareNodes);
  const rows: SpanTreeRowModel[] = [];
  const stack: { node: SpanNode; depth: number }[] = [];
  function append(root: SpanNode) {
    stack.push({ node: root, depth: 0 });
    while (stack.length) {
      const { node, depth } = stack.pop()!;
      if (node.visited) continue;
      node.visited = true;
      const { span, children } = node;
      rows.push({ span, depth, hasChildren: children.length > 0, collapsed: false });
      if (children.length > 1) children.sort(compareNodes);
      for (let i = children.length - 1; i >= 0; i--) {
        stack.push({ node: children[i], depth: depth + 1 });
      }
    }
  }

  for (const root of roots) append(root);
  // A cycle has no root. Start at its first unvisited span so it stays inspectable.
  for (const node of nodes.values()) {
    if (!node.visited) append(node);
  }
  return rows;
}

export function visibleSpanRows(
  rows: SpanTreeRowModel[],
  collapsedSpanIds: ReadonlySet<string>,
): SpanTreeRowModel[] {
  if (!collapsedSpanIds.size) return rows;
  const visible: SpanTreeRowModel[] = [];
  let collapsedDepth = Infinity;
  for (const row of rows) {
    if (row.depth > collapsedDepth) continue;
    const collapsed = collapsedSpanIds.has(spanKey(row.span));
    collapsedDepth = collapsed ? row.depth : Infinity;
    visible.push(collapsed ? { ...row, collapsed } : row);
  }
  return visible;
}

function compareNodes(left: SpanNode, right: SpanNode): number {
  return (
    left.span.start_time_nanos - right.span.start_time_nanos ||
    left.span.span_id.localeCompare(right.span.span_id)
  );
}

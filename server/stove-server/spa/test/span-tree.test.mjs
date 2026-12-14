import assert from "node:assert/strict";
import test from "node:test";
import createJiti from "jiti";

const jiti = createJiti(import.meta.url);
const { buildSpanTree, visibleSpanRows } = await jiti.import("../src/components/span-tree/model.ts");

test("span tree orders a trace and hides collapsed descendants", () => {
  const spans = [
    span("child-late", "root", 30),
    span("root", null, 10),
    span("grandchild", "child-early", 25),
    span("child-early", "root", 20),
  ];

  const expanded = buildSpanTree(spans);
  assert.deepEqual(
    expanded.map((row) => [row.span.span_id, row.depth]),
    [
      ["root", 0],
      ["child-early", 1],
      ["grandchild", 2],
      ["child-late", 1],
    ],
  );

  const collapsed = visibleSpanRows(expanded, new Set(["trace-1:child-early"]));
  assert.deepEqual(
    collapsed.map((row) => row.span.span_id),
    ["root", "child-early", "child-late"],
  );
  assert.equal(collapsed[1].collapsed, true);
});

test("span tree keeps malformed cyclic traces finite and inspectable", () => {
  const rows = buildSpanTree([span("one", "two", 1), span("two", "one", 2)]);
  assert.deepEqual(
    rows.map((row) => row.span.span_id).sort(),
    ["one", "two"],
  );
});

function span(spanId, parentSpanId, startTimeNanos) {
  return {
    id: spanId,
    run_id: "run-1",
    trace_id: "trace-1",
    span_id: spanId,
    parent_span_id: parentSpanId,
    operation_name: spanId,
    service_name: "service",
    start_time_nanos: startTimeNanos,
    end_time_nanos: startTimeNanos + 10,
    status: "OK",
    attributes: "{}",
    exception_type: null,
    exception_message: null,
    exception_stack_trace: null,
  };
}

test("identical span ids in different traces keep separate parents and collapse state", () => {
  const tree = buildSpanTree([
    span("root", null, 1), span("child", "root", 2),
    {...span("root", null, 3), trace_id:"trace-2"}, {...span("child", "root", 4), trace_id:"trace-2"},
  ]);
  const rows = visibleSpanRows(tree, new Set(["trace-1:root"]));
  assert.deepEqual(rows.map(row => [row.span.trace_id,row.span.span_id,row.depth]),
    [["trace-1","root",0],["trace-2","root",0],["trace-2","child",1]]);
});

test("deep traces collapse and reopen without recursion or changing the cached rows", () => {
  const spans = Array.from({ length: 20000 }, (_, i) => span(String(i), i ? String(i - 1) : null, i));
  const tree = buildSpanTree(spans);
  assert.equal(tree.at(-1).depth, spans.length - 1);
  const collapsed = new Set(["trace-1:0", "trace-1:2"]);
  assert.equal(visibleSpanRows(tree, collapsed).length, 1);
  collapsed.delete("trace-1:0");
  assert.equal(visibleSpanRows(tree, collapsed).length, 3);
  assert.equal(tree[0].collapsed, false);
  assert.equal(visibleSpanRows(tree, new Set()).length, spans.length);
});

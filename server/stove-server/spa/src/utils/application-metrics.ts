export type MetricSeries = { name: string; labels: string; value: string };
export type MetricFamily = { name: string; type: string; help: string; series: MetricSeries[] };

const SAMPLE_LINE =
  /^([a-zA-Z_:][\w:]*)(\{(?:[^"{}]|"(?:[^"\\]|\\.)*")*\})?[ \t]+([+-]?(?:Inf|NaN|(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?))(?:[ \t]+-?\d+)?$/i;
const METADATA_LINE = /^# (HELP|TYPE) ([a-zA-Z_:][\w:]*)[ \t]+(.*)$/;
const sampleSuffixes = new Map([
  ["counter", ["total", "created"]],
  ["histogram", ["bucket", "sum", "count", "created"]],
  ["summary", ["sum", "count", "created"]],
]);

export function parseApplicationMetrics(scrape: string) {
  const families = new Map<string, MetricFamily>();
  const samples: MetricSeries[] = [];
  function familyFor(name: string): MetricFamily {
    const existing = families.get(name);
    if (existing) return existing;
    const family = { name, type: "untyped", help: "", series: [] };
    families.set(name, family);
    return family;
  }

  for (const raw of scrape.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    if (line.startsWith("#")) {
      const match = METADATA_LINE.exec(line);
      if (!match) continue;
      const [, kind, name, value] = match;
      const family = familyFor(name);
      if (kind === "TYPE") family.type = value;
      else family.help = value.replace(/\\([n\\])/g, (_, char) => (char === "n" ? "\n" : char));
      continue;
    }
    const match = SAMPLE_LINE.exec(line);
    if (!match) return null;
    const [, name, labels = "", value] = match;
    // Keep the original digits so large counters don't lose precision.
    samples.push({ name, labels, value });
  }

  for (const sample of samples) {
    const family = parentFamily(sample.name, families) ?? familyFor(sample.name);
    family.series.push(sample);
  }
  return {
    families: [...families.values()]
      .filter((family) => family.series.length)
      .sort((a, b) => a.name.localeCompare(b.name)),
    seriesCount: samples.length,
  };
}

function parentFamily(name: string, families: ReadonlyMap<string, MetricFamily>) {
  const split = name.lastIndexOf("_");
  if (split === -1) return;
  const parent = families.get(name.slice(0, split));
  if (parent && sampleSuffixes.get(parent.type)?.includes(name.slice(split + 1))) return parent;
}

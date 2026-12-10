import type { ProfileReport } from "../../api/types";
import { frameKey, type ProfileFrame, profileLabel } from "../../utils/profiles";

/** A method of a class that the heap capture named, which the run's profiles also sampled. */
export interface RelatedFrame {
  class_name: string;
  frame: ProfileFrame;
  metric: string;
  label: string;
  self_percent: number;
}

const MAX_RELATED_FRAMES = 5;

/** Whether a sampled method belongs to the class, including nested and anonymous classes of it. */
function methodOf(className: string, methodName: string): boolean {
  return methodName.startsWith(`${className}.`) || methodName.startsWith(`${className}$`);
}

/**
 * Joins class names from a heap capture, such as the holders on a path to a GC root, with the
 * methods that the run's profiles sampled. It is a name match: a hot method shows where time or
 * allocations went, not that the method caused the retention.
 */
export function relatedFrames(classNames: string[], report: ProfileReport): RelatedFrame[] {
  const classes = [...new Set(classNames)];
  if (classes.length === 0) return [];
  const seen = new Set<string>();
  return report.series
    .flatMap((series) =>
      series.hotspots
        .filter((hotspot) => classes.some((name) => methodOf(name, hotspot.frame.name)))
        .map((hotspot) => ({
          class_name: classes.find((name) => methodOf(name, hotspot.frame.name)) ?? "",
          frame: hotspot.frame,
          metric: series.metric,
          label: profileLabel(series.metric),
          self_percent: hotspot.self_percent,
        })),
    )
    .sort((a, b) => b.self_percent - a.self_percent || a.frame.name.localeCompare(b.frame.name))
    .filter((related) => {
      const key = frameKey(related.frame);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    })
    .slice(0, MAX_RELATED_FRAMES);
}

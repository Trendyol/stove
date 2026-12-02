export type PackageFilter = { prefixes: string[]; exclude: boolean };

/** A heap object can match by its own class or by any owner on its path to a GC root. */
export function matchesPackage(
  { prefixes, exclude }: PackageFilter,
  ...symbols: string[]
): boolean {
  if (!prefixes.length) return !exclude;
  const matched = symbols.some((symbol) => {
    const name = symbol
      .replace(/^java\.lang\.Class<(.+)>$/, "$1")
      .replace(/^\[+L(.+);$/, (_, element: string) => element.replace(/\//g, "."));
    return prefixes.some(
      (prefix) =>
        name === prefix ||
        (name.startsWith(prefix) && "./$:[".includes(name.charAt(prefix.length))),
    );
  });
  return matched !== exclude;
}

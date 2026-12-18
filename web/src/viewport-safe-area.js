function watchSafeArea(changed, sizes) {
  // A host can move clearance between opposite edges without changing their sum.
  // Give each selected edge its own dimension, two per box.
  const observer = new ResizeObserver(changed);
  const bands = [];
  const readings = {};
  const edges = Object.keys(sizes);
  for (let i = 0; i < edges.length; i += 2) {
    const first = edges[i], second = edges[i + 1];
    const band = document.createElement("div");
    band.style.cssText = "position:fixed;top:0;left:0;visibility:hidden;contain:strict";
    // Resize observes layout units. Read the CSS inputs before layout rounds them.
    band.style.setProperty("--exact-band-y", sizes[first]);
    band.style.setProperty("--exact-band-x", sizes[second] ?? "0px");
    band.style.height = "var(--exact-band-y)";
    band.style.width = "var(--exact-band-x)";
    document.documentElement.append(band);
    bands.push(band);
    observer.observe(band);
    const style = getComputedStyle(band);
    readings[first] = () => parseFloat(style.getPropertyValue("--exact-band-y"));
    if (second) readings[second] = () => parseFloat(style.getPropertyValue("--exact-band-x"));
  }
  readings.close = () => {
    observer.disconnect();
    for (const band of bands) band.remove();
  };
  return readings;
}

// A finger's lines are told in batches. A batch belongs to the tab it was made in: once another is
// shown, it goes nowhere.
export function batch(tab: () => number, send: (tab: number, lines: number) => void, after: (fn: () => void) => void): (lines: number) => void {
  let [of, sum, soon] = [0, 0, false];
  return (lines) => {
    if (of !== tab()) [of, sum] = [tab(), 0];
    sum += lines;
    if (sum === 0 || soon) return;
    soon = true;
    after(() => {
      soon = false;
      const n = sum;
      sum = 0;
      if (n !== 0 && of === tab()) send(of, n);
    });
  };
}

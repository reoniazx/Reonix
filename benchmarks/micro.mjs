// For deterministic synchronous operations with scalar results.
import { hrtime } from "node:process";

let sink;
function measure(operation) {
  function batch(n) {
    const start = hrtime.bigint();
    for (let i = 0; i < n; i++) sink = operation();
    return Number(hrtime.bigint() - start);
  }
  let n = 1;
  while (n < 2 ** 28) {
    const ns = batch(n);
    if (ns >= 5e6) break;
    n = Math.min(2 ** 28, n * Math.max(2, Math.min(16, Math.floor(7e6 / Math.max(1, ns)))));
  }
  return [batch(n), n];
}

export function pair(a, b) {
  const expected = a();
  function verify(value) {
    if (!Object.is(value, expected)) throw new Error("A/B results differ");
  }
  verify(b());
  const results = [];
  for (const i of process.env.REONIX_ORDER === "BA" ? [1, 0] : [0, 1]) {
    results[i] = measure(i ? b : a);
    verify(sink);
  }
  verify(a());
  verify(b());
  console.log(JSON.stringify(results));
  console.log(String(expected));
}

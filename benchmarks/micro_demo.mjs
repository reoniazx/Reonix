import { pair } from "./micro.mjs";
const data = Uint32Array.from({length: Number(process.argv[2])}, (_, i) => i % 100);
pair(() => {
  let pairs = 0;
  for (let i = 0; i < data.length; i++)
    for (let j = 0; j < i; j++) pairs += Number(data[i] === data[j]);
  return pairs;
}, () => {
  const counts = new Uint32Array(100);
  let pairs = 0;
  for (const x of data) pairs += counts[x]++;
  return pairs;
});

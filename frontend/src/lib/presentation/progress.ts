export function formatProgress(ticks: number, scale: number): string {
  let a = ticks;
  let b = scale;
  while (b) [a, b] = [b, a % b];
  const numerator = ticks / a;
  const denominator = scale / a;
  if (denominator === 1) return String(numerator);

  let remainder = numerator % denominator;
  let decimals = "";
  while (remainder && decimals.length < 32) {
    remainder *= 10;
    decimals += Math.floor(remainder / denominator);
    remainder %= denominator;
  }
  return remainder ? `${numerator}/${denominator}` : `${Math.floor(numerator / denominator)}.${decimals}`;
}

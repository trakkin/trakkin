const maximumTicks = 4_294_967_295n;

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

export function parseProgress(text: string, scale: number): number {
  const parts = text.length <= 64 && /^(\d+)(?:\.(\d+)|\/(\d+))?$/.exec(text);
  if (!parts) throw new Error("Enter a nonnegative whole number, decimal, or fraction.");
  const [, whole, decimals = "", divisor] = parts;
  const numerator = BigInt(whole + decimals) * BigInt(scale);
  const denominator = divisor ? BigInt(divisor) : 10n ** BigInt(decimals.length);
  if (!denominator || numerator % denominator !== 0n) {
    throw new Error(`Enter an exact multiple of ${formatProgress(1, scale)}.`);
  }
  const ticks = numerator / denominator;
  if (ticks > maximumTicks) throw new Error("Progress exceeds the provider's supported range.");
  return Number(ticks);
}

/** Compact symbol for amounts; keep ISO codes in storage and currency settings. */
export function currencySymbol(currency: string): string {
  if (!currency) return '';
  try {
    return new Intl.NumberFormat('en-US', { style: 'currency', currency, currencyDisplay: 'narrowSymbol' })
      .formatToParts(0).find(part => part.type === 'currency')?.value ?? currency;
  } catch { return currency; }
}

// Keep every nanounit; converting to Number would round large balances.
export function money(nanos: string, currency: string) {
  const amount = BigInt(nanos);
  const sign = amount < 0n ? '-' : '';
  const absolute = amount < 0n ? -amount : amount;
  const fraction = (absolute % 1_000_000_000n).toString().padStart(9, '0').replace(/0+$/, '');
  const symbol = currencySymbol(currency);
  const prefix = symbol && /^[A-Z]{3}$/.test(symbol) ? `${symbol} ` : symbol;
  return `${sign}${prefix}${absolute / 1_000_000_000n}${fraction ? '.' + fraction : '.00'}`;
}

const NANOS_PER_UNIT = 1_000_000_000n;
const MAX_NANOS = 9_223_372_036_854_775_807n;

/** Parse currency units exactly; zero is opt-in for approved credit policies. */
export function amountToNanos(amount: string, allowZero = false): string {
  if (/^\d+\.$/.test(amount.trim())) throw new Error('Enter digits after the decimal point.');
  const match = /^(\d+)(?:\.(\d{1,9}))?$/.exec(amount.trim());
  if (!match) throw new Error('Enter an amount with no more than 9 decimal places.');
  const whole = BigInt(match[1]);
  const fraction = BigInt((match[2] ?? '').padEnd(9, '0') || '0');
  const nanos = whole * NANOS_PER_UNIT + fraction;
  if (nanos === 0n && !allowZero) throw new Error('Enter a budget greater than zero.');
  if (nanos > MAX_NANOS) throw new Error('Amount exceeds the supported range.');
  return nanos.toString();
}

/** Editable currency units use the same exact formatting as reported money. */
export function amountFromNanos(nanos: string): string {
  if (!/^\d{1,19}$/.test(nanos) || BigInt(nanos) > MAX_NANOS) throw new Error('Invalid currency amount.');
  return money(nanos, '').trim();
}

function formatExactCommaMoney(nanos: bigint | string, currency: string, minDecimals: number): string {
  const val = typeof nanos === 'bigint' ? nanos : BigInt(nanos || '0');
  const negative = val < 0n;
  const abs = negative ? -val : val;
  const whole = abs / NANOS_PER_UNIT;
  const rawFrac = (abs % NANOS_PER_UNIT).toString().padStart(9, '0').replace(/0+$/, '');
  const frac = rawFrac.length < minDecimals ? rawFrac.padEnd(minDecimals, '0') : rawFrac;
  const wholeFormatted = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const sym = currencySymbol(currency);
  const prefix = sym && /^[A-Z]{3}$/.test(sym) ? `${sym} ` : sym;
  return `${negative && abs > 0n ? '-' : ''}${prefix}${wholeFormatted}.${frac}`;
}

function currencyPrefix(currency: string): string {
  const sym = currencySymbol(currency);
  return sym && /^[A-Z]{3}$/.test(sym) ? `${sym} ` : sym;
}

function formatRoundedCommaMoney(
  nanos: bigint | string,
  currency: string,
  decimals: number,
  minDecimals: number,
  belowQuantumFloor: boolean,
): string {
  const val = typeof nanos === 'bigint' ? nanos : BigInt(nanos || '0');
  const negative = val < 0n;
  const abs = negative ? -val : val;
  const prefix = currencyPrefix(currency);
  const step = 10n ** BigInt(9 - decimals);
  if (belowQuantumFloor && abs > 0n && abs < step) {
    const floorStr = decimals === 0 ? '1' : `0.${'0'.repeat(decimals - 1)}1`;
    return `${negative ? '-' : ''}<${prefix}${floorStr}`;
  }
  const scaled = (abs + step / 2n) / step;
  const scale = 10n ** BigInt(decimals);
  const whole = scaled / scale;
  const wholeFormatted = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const rawFrac = (scaled % scale).toString().padStart(decimals, '0').replace(/0+$/, '');
  const frac = decimals === 0 ? '' : rawFrac.length < minDecimals ? rawFrac.padEnd(minDecimals, '0') : rawFrac;
  return `${negative && scaled > 0n ? '-' : ''}${prefix}${wholeFormatted}${frac ? `.${frac}` : ''}`;
}

/**
 * Formats financial statement figures (revenue, costs, payables, cash receipts, balances)
 * with at least 4 decimal places (.0000) while preserving full sub-4-decimal nanounit precision.
 */
export function formatFinancialMoney(nanos: bigint | string, currency: string): string {
  return formatExactCommaMoney(nanos, currency, 4);
}

/**
 * Statement money formatter (U1 .70/.71): uses exact BigInt decimal arithmetic from
 * stored nanounits, preserving at least 2 decimals (.00) and ALL significant fractional
 * digits up to 9 decimals so balances, spend, and subtotals reconcile exactly across
 * every screen and printed statement (never rounds `$0.002262` into `$0.0023`).
 */
export function formatStatementMoney(nanos: bigint | string, currency: string, minDecimals = 2): string {
  return formatExactCommaMoney(nanos, currency, minDecimals);
}

/**
 * Compact rate formatter for dense quote cells: preserves exact values up to
 * 6 decimal places (at least 2 decimals) and renders sub-$0.000001 non-zero rates as `<$0.000001`.
 */
export function formatCompactRateMoney(nanos: bigint | string, currency: string, maxDecimals = 6): string {
  return formatRoundedCommaMoney(nanos, currency, maxDecimals, 2, true);
}

/**
 * Headline balance formatter (U1 .70): renders exact BigInt decimal precision with at
 * least 2 decimal places (.00) and ALL significant fractional nanounit digits so list,
 * detail, workspace spend, and statement balances always agree without hover tooltips
 * (e.g. `-$0.001396` never rounds to `-$0.0014`, `-$0.000262` never rounds to `-$0.0003`).
 */
export function formatBalanceMoney(nanos: bigint | string, currency: string): string {
  return formatExactCommaMoney(nanos, currency, 2);
}

/**
 * Formats model unit prices / offer quotes with at least 2 decimal places (.00)
 * while preserving full significant nanounit precision (up to 9 decimal places).
 */
export function formatRateMoney(nanos: bigint | string, currency: string): string {
  return formatExactCommaMoney(nanos, currency, 2);
}

export interface PlatformUnitInfo {
  revision: string;
  name: string;
  display_precision: number;
  atoms_per_unit: string;
}

export function clampDisplayPrecision(precision?: number | null): number {
  if (typeof precision !== 'number' || !Number.isFinite(precision)) return 2;
  return Math.max(0, Math.min(9, Math.trunc(precision)));
}

/**
 * Summary formatter for branded Credits (`10^9` atoms = `1` unit).
 * Positive sub-quantum amounts (`1` to `10^(9 - display_precision) - 1` atoms)
 * never render as `0`; they render as `< 0.01 <Unit>` (or the configured quantum).
 */
export function formatUnitAtoms(
  atoms: bigint | string | null | undefined,
  unitName: string,
  displayPrecision = 2,
): string {
  const label = unitName?.trim() || 'Credits';
  const prec = clampDisplayPrecision(displayPrecision);
  const val = typeof atoms === 'bigint' ? atoms : BigInt(atoms || '0');
  const negative = val < 0n;
  const abs = negative ? -val : val;
  const quantumAtoms = 10n ** BigInt(9 - prec);
  if (abs > 0n && abs < quantumAtoms) {
    const quantumStr = prec === 0 ? '1' : `0.${'0'.repeat(prec - 1)}1`;
    return `${negative ? '-' : ''}< ${quantumStr} ${label}`;
  }
  const whole = abs / NANOS_PER_UNIT;
  const wholeFormatted = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const rawFrac = (abs % NANOS_PER_UNIT).toString().padStart(9, '0').replace(/0+$/, '');
  const frac = prec === 0 && rawFrac.length === 0
    ? ''
    : rawFrac.length < prec
      ? rawFrac.padEnd(prec, '0')
      : rawFrac;
  const numberPart = frac ? `${wholeFormatted}.${frac}` : wholeFormatted;
  return `${negative && abs > 0n ? '-' : ''}${numberPart} ${label}`;
}

/**
 * Customer-facing summary formatter. Rounds to the configured display precision
 * (display only; stored atoms and arithmetic never change). Positive values that
 * would round to zero keep the existing `< 0.01 <Unit>` safeguard.
 */
export function formatDisplayUnitAtoms(
  atoms: bigint | string | null | undefined,
  unitName: string,
  displayPrecision = 2,
): string {
  const label = unitName?.trim() || 'Credits';
  const prec = clampDisplayPrecision(displayPrecision);
  const val = typeof atoms === 'bigint' ? atoms : BigInt(atoms || '0');
  const negative = val < 0n;
  const abs = negative ? -val : val;
  const quantumAtoms = 10n ** BigInt(9 - prec);
  if (abs > 0n && abs < quantumAtoms) {
    const quantumStr = prec === 0 ? '1' : `0.${'0'.repeat(prec - 1)}1`;
    return `${negative ? '-' : ''}< ${quantumStr} ${label}`;
  }
  const rounded = quantumAtoms > 1n ? (abs + quantumAtoms / 2n) / quantumAtoms * quantumAtoms : abs;
  const whole = rounded / NANOS_PER_UNIT;
  const wholeFormatted = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const rawFrac = (rounded % NANOS_PER_UNIT).toString().padStart(9, '0').replace(/0+$/, '');
  const frac = rawFrac.length < prec ? rawFrac.padEnd(prec, '0') : rawFrac;
  const numberPart = frac ? `${wholeFormatted}.${frac}` : wholeFormatted;
  return `${negative && abs > 0n ? '-' : ''}${numberPart} ${label}`;
}

/**
 * Exact decimal + atom formatter for details, statements, tooltips, and audit modals.
 * Never truncates sub-quantum precision.
 */
export function formatExactUnitAtoms(
  atoms: bigint | string | null | undefined,
  unitName: string,
  displayPrecision = 2,
): string {
  const label = unitName?.trim() || 'Credits';
  const prec = clampDisplayPrecision(displayPrecision);
  const val = typeof atoms === 'bigint' ? atoms : BigInt(atoms || '0');
  const negative = val < 0n;
  const abs = negative ? -val : val;
  const whole = abs / NANOS_PER_UNIT;
  const wholeFormatted = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const rawFrac = (abs % NANOS_PER_UNIT).toString().padStart(9, '0').replace(/0+$/, '');
  const frac = prec === 0 && rawFrac.length === 0
    ? ''
    : rawFrac.length < prec
      ? rawFrac.padEnd(prec, '0')
      : rawFrac;
  const numberPart = frac ? `${wholeFormatted}.${frac}` : wholeFormatted;
  return `${negative && abs > 0n ? '-' : ''}${numberPart} ${label}`;
}

export function unitAmountToAtoms(amount: string, allowZero = false): string {
  const match = /^(\d+)(?:\.(\d{1,9}))?$/.exec(amount.trim());
  if (!match) throw new Error('Enter a Credits amount with no more than 9 decimal places.');
  const whole = BigInt(match[1]);
  const fraction = BigInt((match[2] ?? '').padEnd(9, '0') || '0');
  const atoms = whole * NANOS_PER_UNIT + fraction;
  if (atoms === 0n && !allowZero) throw new Error('Enter a Credits amount greater than zero.');
  if (atoms > MAX_NANOS) throw new Error('Credits amount exceeds the supported range.');
  return atoms.toString();
}

export function unitAmountFromAtoms(atoms: string, displayPrecision = 2): string {
  if (!/^\d{1,19}$/.test(atoms) || BigInt(atoms) > MAX_NANOS) throw new Error('Invalid Credits amount.');
  const prec = clampDisplayPrecision(displayPrecision);
  const abs = BigInt(atoms);
  const whole = abs / NANOS_PER_UNIT;
  const rawFrac = (abs % NANOS_PER_UNIT).toString().padStart(9, '0').replace(/0+$/, '');
  const frac = prec === 0 && rawFrac.length === 0
    ? ''
    : rawFrac.length < prec
      ? rawFrac.padEnd(prec, '0')
      : rawFrac;
  return frac ? `${whole}.${frac}` : `${whole}`;
}

/**
 * Standard-unit decimal text from an API summary (for example `"69.00"`).
 * Groups the whole number without converting to Number, so large balances and
 * sub-quantum values stay exact.
 */
export function formatUnitAmountText(amount: string, unitName: string): string {
  const label = unitName?.trim() || 'Credits';
  const match = /^(-?)(\d+)(?:\.(\d+))?$/.exec(amount.trim());
  if (!match) return `${amount} ${label}`;
  const whole = match[2].replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const fraction = match[3] ? `.${match[3]}` : '';
  return `${match[1]}${whole}${fraction} ${label}`;
}

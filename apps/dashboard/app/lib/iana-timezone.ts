/**
 * Strict IANA business-timezone boundary conversions for half-open [from, until)
 * procurement and pricing windows.
 *
 * Invariants:
 * - Never silently falls back to UTC when an invalid IANA timezone is supplied.
 * - Never silently rolls over impossible calendar dates (e.g. 2026-02-29, 2026-02-30, 2026-04-31).
 * - Never silently shifts nonexistent DST spring-forward local times.
 * - Preserves non-midnight local precision (`YYYY-MM-DD HH:MM:SS` + optional fractional seconds)
 *   identically across table display and editor readback.
 */

export type LocalBoundaryParseError =
  | 'invalid_timezone'
  | 'invalid_format'
  | 'invalid_calendar_date'
  | 'invalid_time'
  | 'nonexistent_local_time';

export type LocalBoundaryToUtcResult =
  | { ok: true; utcIso: string; normalizedLocal: string; isMidnight: boolean }
  | { ok: false; error: LocalBoundaryParseError };

export type UtcToLocalBoundaryResult =
  | {
      ok: true;
      date: string;
      time: string;
      fractional: string;
      isMidnight: boolean;
      display: string;
    }
  | { ok: false; error: 'invalid_timezone' | 'invalid_timestamp' };

export const COMMON_IANA_TIMEZONES: ReadonlyArray<string> = [
  'UTC',
  'Asia/Shanghai',
  'Asia/Tokyo',
  'Asia/Singapore',
  'America/Los_Angeles',
  'America/New_York',
  'Europe/London',
  'Europe/Berlin',
];

const SUPPORTED_IANA_SET: ReadonlySet<string> | null = (() => {
  try {
    const intl = Intl as typeof Intl & { supportedValuesOf?: (key: string) => string[] };
    if (typeof intl.supportedValuesOf === 'function') {
      const set = new Set<string>(intl.supportedValuesOf('timeZone'));
      set.add('UTC');
      set.add('Etc/UTC');
      return set;
    }
  } catch {
    // Fall through to Intl.DateTimeFormat probe below.
  }
  return null;
})();

export function isValidIanaTimeZone(raw: string): boolean {
  if (typeof raw !== 'string') return false;
  if (!raw || raw !== raw.trim()) return false;
  if (raw.length > 64 || !/^[A-Za-z0-9_+\-/]+$/.test(raw)) return false;
  if (SUPPORTED_IANA_SET && !SUPPORTED_IANA_SET.has(raw)) {
    // Accept canonical Etc/GMT... or valid Intl aliases only if Intl resolves them cleanly
    // and they contain a slash or equal UTC (rejecting ambiguous abbreviations like CST/PST).
    if (raw !== 'UTC' && !raw.includes('/')) return false;
  } else if (!SUPPORTED_IANA_SET && raw !== 'UTC' && !raw.includes('/')) {
    return false;
  }
  try {
    new Intl.DateTimeFormat('en-US', { timeZone: raw }).format(0);
    return true;
  } catch {
    return false;
  }
}

export function detectBrowserIanaTimeZone(): string {
  try {
    const detected = Intl.DateTimeFormat().resolvedOptions().timeZone;
    if (detected && isValidIanaTimeZone(detected)) return detected;
  } catch {
    // Ignore environment detection failure.
  }
  return 'UTC';
}

function isLeapYear(year: number): boolean {
  return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
}

function daysInMonth(year: number, month: number): number {
  switch (month) {
    case 1:
    case 3:
    case 5:
    case 7:
    case 8:
    case 10:
    case 12:
      return 31;
    case 4:
    case 6:
    case 9:
    case 11:
      return 30;
    case 2:
      return isLeapYear(year) ? 29 : 28;
    default:
      return 0;
  }
}

function pad2(n: number): string {
  return String(n).padStart(2, '0');
}

function pad4(n: number): string {
  return String(n).padStart(4, '0');
}

type WallParts = {
  year: number;
  month: number;
  day: number;
  hour: number;
  minute: number;
  second: number;
};

function getWallPartsInTimeZone(utcMs: number, timeZone: string): WallParts {
  const formatter = new Intl.DateTimeFormat('en-CA', {
    timeZone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  });
  const parts = formatter.formatToParts(new Date(utcMs));
  const map: Record<string, string> = {};
  for (const p of parts) {
    if (p.type !== 'literal') map[p.type] = p.value;
  }
  const rawHour = Number(map.hour);
  return {
    year: Number(map.year),
    month: Number(map.month),
    day: Number(map.day),
    hour: rawHour === 24 ? 0 : rawHour,
    minute: Number(map.minute),
    second: Number(map.second),
  };
}

function wallPartsEqual(a: WallParts, b: WallParts): boolean {
  return (
    a.year === b.year &&
    a.month === b.month &&
    a.day === b.day &&
    a.hour === b.hour &&
    a.minute === b.minute &&
    a.second === b.second
  );
}

function extractFractionalSuffix(iso: string): string {
  const match = iso.match(/\.(\d{1,9})(?:Z|[+-]\d{2}:\d{2})$/i);
  if (!match) return '';
  const trimmed = match[1].replace(/0+$/, '');
  return trimmed ? `.${trimmed}` : '';
}

/**
 * Format a UTC ISO timestamp into its exact local wall-clock boundary in `timeZone`.
 * Preserves non-midnight `HH:MM:SS` (and non-zero fractional seconds) so table display
 * and editor readback match identically.
 */
export function utcIsoToLocalBoundary(isoUtc: string, timeZone: string): UtcToLocalBoundaryResult {
  if (!isValidIanaTimeZone(timeZone)) {
    return { ok: false, error: 'invalid_timezone' };
  }
  const trimmed = isoUtc.trim();
  const parsedMs = Date.parse(trimmed);
  if (!Number.isFinite(parsedMs)) {
    return { ok: false, error: 'invalid_timestamp' };
  }
  // Truncate sub-second ms before Intl formatting so sub-second precision is handled separately.
  const wholeSecMs = Math.floor(parsedMs / 1000) * 1000;
  const fractional = extractFractionalSuffix(trimmed);
  const wall = getWallPartsInTimeZone(wholeSecMs, timeZone);
  const date = `${pad4(wall.year)}-${pad2(wall.month)}-${pad2(wall.day)}`;
  const time = `${pad2(wall.hour)}:${pad2(wall.minute)}:${pad2(wall.second)}`;
  const isMidnight = wall.hour === 0 && wall.minute === 0 && wall.second === 0 && fractional === '';
  const display = isMidnight ? date : `${date} ${time}${fractional}`;
  return { ok: true, date, time, fractional, isMidnight, display };
}

/**
 * Return today's local `YYYY-MM-DD` date in the given valid IANA timezone.
 */
export function todayDateInTimeZone(timeZone: string, now: Date = new Date()): string {
  const tz = isValidIanaTimeZone(timeZone) ? timeZone : 'UTC';
  const wall = getWallPartsInTimeZone(now.getTime(), tz);
  return `${pad4(wall.year)}-${pad2(wall.month)}-${pad2(wall.day)}`;
}

/**
 * Strictly convert a local boundary (`YYYY-MM-DD` for local 00:00:00, or
 * `YYYY-MM-DD HH:MM(:SS(.frac)?)?` / `YYYY-MM-DDTHH:MM(:SS(.frac)?)?`) in a valid
 * IANA timezone to an exact UTC RFC 3339 timestamp (`...Z`).
 *
 * Rejects invalid timezones, invalid calendar dates, invalid clock values, and
 * nonexistent DST spring-forward local times without silently shifting them.
 */
export function localBoundaryToUtcIso(rawInput: string, timeZone: string): LocalBoundaryToUtcResult {
  if (!isValidIanaTimeZone(timeZone)) {
    return { ok: false, error: 'invalid_timezone' };
  }
  const trimmed = rawInput.trim();
  const match = trimmed.match(
    /^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,6}))?)?)?$/,
  );
  if (!match) {
    return { ok: false, error: 'invalid_format' };
  }
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hasTime = match[4] !== undefined;
  const hour = hasTime ? Number(match[4]) : 0;
  const minute = hasTime ? Number(match[5]) : 0;
  const second = match[6] !== undefined ? Number(match[6]) : 0;
  const rawFrac = match[7] ?? '';
  const normalizedFrac = rawFrac.replace(/0+$/, '');

  if (year < 1970 || year > 2200 || month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) {
    return { ok: false, error: 'invalid_calendar_date' };
  }
  if (hour > 23 || minute > 59 || second > 59) {
    return { ok: false, error: 'invalid_time' };
  }

  const target: WallParts = { year, month, day, hour, minute, second };
  const targetAsUtc = Date.UTC(year, month - 1, day, hour, minute, second);

  // Solve `getWallPartsInTimeZone(utcMs, timeZone) === target` from multiple starting
  // offsets so DST fall-back repeated hours and spring-forward gaps are resolved exactly.
  const exactMatches = new Set<number>();
  const seeds = [targetAsUtc, targetAsUtc - 7_200_000, targetAsUtc + 7_200_000];
  for (const seed of seeds) {
    let candidate = seed;
    for (let i = 0; i < 4; i++) {
      const observed = getWallPartsInTimeZone(candidate, timeZone);
      const observedAsUtc = Date.UTC(
        observed.year,
        observed.month - 1,
        observed.day,
        observed.hour,
        observed.minute,
        observed.second,
      );
      const diff = observedAsUtc - targetAsUtc;
      if (diff === 0) break;
      candidate -= diff;
    }
    if (wallPartsEqual(getWallPartsInTimeZone(candidate, timeZone), target)) {
      exactMatches.add(candidate);
    }
  }

  if (exactMatches.size === 0) {
    return { ok: false, error: 'nonexistent_local_time' };
  }

  // Deterministic earliest UTC instant for repeated DST fall-back wall times.
  const chosenUtcMs = Math.min(...exactMatches);
  const utcDate = new Date(chosenUtcMs);
  const baseIso = utcDate.toISOString().slice(0, 19); // YYYY-MM-DDTHH:MM:SS
  const utcIso = normalizedFrac ? `${baseIso}.${normalizedFrac}Z` : `${baseIso}Z`;
  const isMidnight = hour === 0 && minute === 0 && second === 0 && normalizedFrac === '';
  const dateStr = `${pad4(year)}-${pad2(month)}-${pad2(day)}`;
  const normalizedLocal = isMidnight
    ? dateStr
    : `${dateStr} ${pad2(hour)}:${pad2(minute)}:${pad2(second)}${normalizedFrac ? `.${normalizedFrac}` : ''}`;
  return { ok: true, utcIso, normalizedLocal, isMidnight };
}

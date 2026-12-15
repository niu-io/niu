import { describe, expect, it } from 'vitest';
import {
  isValidIanaTimeZone,
  localBoundaryToUtcIso,
  utcIsoToLocalBoundary,
} from '@/lib/iana-timezone';

describe('IANA business timezone boundary conversions', () => {
  it('converts Asia/Shanghai local midnight boundaries accurately to UTC and reads back identically', () => {
    const start = localBoundaryToUtcIso('2027-01-01', 'Asia/Shanghai');
    expect(start).toEqual({
      ok: true,
      utcIso: '2026-12-31T16:00:00Z',
      normalizedLocal: '2027-01-01',
      isMidnight: true,
    });

    const end = localBoundaryToUtcIso('2027-04-01', 'Asia/Shanghai');
    expect(end).toEqual({
      ok: true,
      utcIso: '2027-03-31T16:00:00Z',
      normalizedLocal: '2027-04-01',
      isMidnight: true,
    });

    const readBackStart = utcIsoToLocalBoundary('2026-12-31T16:00:00Z', 'Asia/Shanghai');
    expect(readBackStart).toMatchObject({ ok: true, date: '2027-01-01', isMidnight: true, display: '2027-01-01' });

    const readBackEnd = utcIsoToLocalBoundary('2027-03-31T16:00:00Z', 'Asia/Shanghai');
    expect(readBackEnd).toMatchObject({ ok: true, date: '2027-04-01', isMidnight: true, display: '2027-04-01' });
  });

  it('preserves non-midnight and sub-second precision identically across display and edit round-trip', () => {
    const readBack = utcIsoToLocalBoundary('2026-12-31T17:30:45.25Z', 'Asia/Shanghai');
    expect(readBack).toEqual({
      ok: true,
      date: '2027-01-01',
      time: '01:30:45',
      fractional: '.25',
      isMidnight: false,
      display: '2027-01-01 01:30:45.25',
    });

    const backToUtc = localBoundaryToUtcIso('2027-01-01 01:30:45.25', 'Asia/Shanghai');
    expect(backToUtc).toEqual({
      ok: true,
      utcIso: '2026-12-31T17:30:45.25Z',
      normalizedLocal: '2027-01-01 01:30:45.25',
      isMidnight: false,
    });
  });

  it('handles DST transitions accurately and rejects nonexistent spring-forward times without silent shifting', () => {
    // America/New_York 2026-03-08 clocks spring forward from 01:59:59 EST (-05:00) to 03:00:00 EDT (-04:00).
    const nonexistent = localBoundaryToUtcIso('2026-03-08 02:30:00', 'America/New_York');
    expect(nonexistent).toEqual({ ok: false, error: 'nonexistent_local_time' });

    const beforeDst = localBoundaryToUtcIso('2026-03-08', 'America/New_York');
    expect(beforeDst).toMatchObject({ ok: true, utcIso: '2026-03-08T05:00:00Z' });

    const afterDst = localBoundaryToUtcIso('2026-03-09', 'America/New_York');
    expect(afterDst).toMatchObject({ ok: true, utcIso: '2026-03-09T04:00:00Z' });

    // Fall-back day 2026-11-01 01:30 occurs twice; resolves deterministically to earliest exact match (EDT -04:00).
    const fallBack = localBoundaryToUtcIso('2026-11-01 01:30:00', 'America/New_York');
    expect(fallBack).toMatchObject({ ok: true, utcIso: '2026-11-01T05:30:00Z' });
  });

  it('rejects impossible calendar dates, invalid times, and invalid IANA timezones without silent coercion', () => {
    expect(isValidIanaTimeZone('Asia/Shanghai')).toBe(true);
    expect(isValidIanaTimeZone('UTC')).toBe(true);
    expect(isValidIanaTimeZone('Mars/Olympus')).toBe(false);
    expect(isValidIanaTimeZone('CST')).toBe(false);
    expect(isValidIanaTimeZone('')).toBe(false);

    expect(localBoundaryToUtcIso('2026-02-29', 'UTC')).toEqual({ ok: false, error: 'invalid_calendar_date' });
    expect(localBoundaryToUtcIso('2026-02-30', 'Asia/Shanghai')).toEqual({ ok: false, error: 'invalid_calendar_date' });
    expect(localBoundaryToUtcIso('2026-04-31', 'UTC')).toEqual({ ok: false, error: 'invalid_calendar_date' });
    expect(localBoundaryToUtcIso('2028-02-29', 'UTC')).toMatchObject({ ok: true, utcIso: '2028-02-29T00:00:00Z' });
    expect(localBoundaryToUtcIso('2026-12-15 25:00:00', 'UTC')).toEqual({ ok: false, error: 'invalid_time' });
    expect(localBoundaryToUtcIso('2026-12-15', 'Invalid/Zone')).toEqual({ ok: false, error: 'invalid_timezone' });
  });
});

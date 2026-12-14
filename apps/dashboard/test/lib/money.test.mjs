import { describe, expect, it } from 'vitest';
import { amountFromNanos, amountToNanos, formatBalanceMoney, formatCompactRateMoney, formatDisplayUnitAtoms, formatFinancialMoney, formatRateMoney, formatStatementMoney, money } from '../../app/lib/money.ts';

describe('money formatting', () => {
  it('retains nanounits beyond Number precision', () => {
    expect(money('9007199254740993', 'USD')).toBe('$9007199.254740993');
    expect(money('9223372036854775807', 'USD')).toBe('$9223372036.854775807');
    expect(money('1', 'EUR')).toBe('€0.000000001');
    expect(money('0', 'USD')).toBe('$0.00');
    expect(money('-1', 'USD')).toBe('-$0.000000001');
  });

  it('formats financial and rate amounts with exact sub-4-decimal nanounits and comma grouping', () => {
    expect(formatFinancialMoney('800000000', 'USD')).toBe('$0.8000');
    expect(formatFinancialMoney('100000000000', 'USD')).toBe('$100.0000');
    expect(formatFinancialMoney('12345', 'USD')).toBe('$0.000012345');
    expect(formatFinancialMoney('-1', 'USD')).toBe('-$0.000000001');
    expect(formatFinancialMoney('9223372036854775807', 'USD')).toBe('$9,223,372,036.854775807');
    expect(formatRateMoney('3000000', 'USD')).toBe('$0.003');
    expect(formatRateMoney('2400000000', 'USD')).toBe('$2.40');
    expect(formatStatementMoney('800000000', 'USD')).toBe('$0.80');
    expect(formatStatementMoney('123456789', 'USD')).toBe('$0.123456789');
    expect(formatStatementMoney('2262000', 'USD')).toBe('$0.002262');
    expect(formatStatementMoney('12345', 'USD')).toBe('$0.000012345');
    expect(formatStatementMoney('-1', 'USD')).toBe('-$0.000000001');
    expect(formatStatementMoney('0', 'USD')).toBe('$0.00');
    expect(formatCompactRateMoney('3000000', 'USD')).toBe('$0.003');
    expect(formatCompactRateMoney('2400000000', 'USD')).toBe('$2.40');
    expect(formatCompactRateMoney('1', 'USD')).toBe('<$0.000001');
    expect(formatCompactRateMoney('0', 'USD')).toBe('$0.00');
    expect(amountFromNanos('12345')).toBe('0.000012345');
  });
});

describe('cash amount input', () => {
  it('converts decimal amounts to exact nanounits', () => {
    expect(amountToNanos('9007199.254740993')).toBe('9007199254740993');
    expect(amountToNanos('0.000000001')).toBe('1');
    expect(() => amountToNanos('0.', true)).toThrow('Enter digits after the decimal point.');
    expect(amountToNanos('1250.12')).toBe('1250120000000');
  });

  it('rejects zero, excess precision and values outside PostgreSQL BIGINT', () => {
    for (const value of ['0', '0.000000000', '1e3', '1.0000000001', '9223372036.854775808']) {
      expect(() => amountToNanos(value)).toThrow();
    }
  });
});

describe('customer-facing unit display', () => {
  it('rounds only the displayed charge and preserves the sub-quantum warning', () => {
    expect(formatDisplayUnitAtoms('10123456789', 'Credits')).toBe('10.12 Credits');
    expect(formatDisplayUnitAtoms('10000000000', 'Credits')).toBe('10.00 Credits');
    expect(formatDisplayUnitAtoms('1', 'Credits')).toBe('< 0.01 Credits');
    expect(formatDisplayUnitAtoms('1234567890', 'Credits', 0)).toBe('1 Credits');
    expect(formatDisplayUnitAtoms('-10123456789', 'Credits')).toBe('-10.12 Credits');
  });
});

describe('headline balance formatting (U1 .70 exact precision)', () => {
  it('preserves every significant fractional nanounit digit without rounding discrepancies', () => {
    expect(formatBalanceMoney('-262000', 'USD')).toBe('-$0.000262');
    expect(formatBalanceMoney('-1396000', 'USD')).toBe('-$0.001396');
    expect(formatBalanceMoney('2262000', 'USD')).toBe('$0.002262');
    expect(formatBalanceMoney('3999999270', 'USD')).toBe('$3.99999927');
    expect(formatBalanceMoney('0', 'USD')).toBe('$0.00');
    expect(formatBalanceMoney('1500000000', 'USD')).toBe('$1.50');
  });
});

import { readFileSync } from 'node:fs';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import ApiExplorer from '../../../../docs/src/components/live-api/ApiExplorer';

vi.mock('../../../../docs/src/components/live-api/OperationTryIt', () => ({
  default: ({ operation }: { operation: { route: string } }) => <output>{operation.route}</output>,
}));

afterEach(() => vi.unstubAllGlobals());

it('keeps the mounted runner in the filtered directory and restores the explicit selection', async () => {
  const spec = readFileSync('../../contracts/generated/public-openapi.json', 'utf8');
  vi.stubGlobal('fetch', async () => new Response(spec));
  render(<ApiExplorer />);
  const query = await screen.findByRole('searchbox');
  const runner = () => document.querySelector('output')?.textContent;
  await waitFor(() => expect(runner()).toBe('/v1/chat/completions'));
  fireEvent.change(query, { target: { value: 'getKeyCredits' } });
  expect(runner()).toBe('/v1/credits');
  fireEvent.change(query, { target: { value: 'unmatched-operation' } });
  expect(runner()).toBeUndefined();
  fireEvent.change(query, { target: { value: '' } });
  expect(runner()).toBe('/v1/chat/completions');
});

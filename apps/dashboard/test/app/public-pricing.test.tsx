import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, Outlet, RouterProvider } from 'react-router';
import PublicPricingRoute from '@/features/pricing/public-page';
import { invalidateQueries } from '@/lib/query-cache';
import type { DashboardContext } from '@/shell/dashboard-context';

function stubDashboardContext(overrides?: Partial<DashboardContext>): DashboardContext {
  return {
    token: '',
    sessionChecked: true,
    session: null,
    organizations: [],
    organization: null,
    workspaces: [],
    workspace: null,
    workspaceLoading: false,
    models: [],
    modelsLoading: false,
    modelsError: '',
    refreshModels: vi.fn(),
    reloadWorkspaces: vi.fn(),
    selectWorkspace: vi.fn(),
    selectOrganization: vi.fn(),
    createWorkspace: vi.fn(),
    createOrganization: vi.fn(),
    connectWithToken: vi.fn(),
    signOut: vi.fn(),
    error: '',
    ...overrides,
  } as unknown as DashboardContext;
}

describe('Public /pricing page', () => {
  beforeEach(() => {
    invalidateQueries(() => true);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    invalidateQueries(() => true);
  });

  it('renders live published model rates unauthenticated and supports search and empty state', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({
          billing_mode: 'currency',
          data: [
            {
              id: 'anthropic/claude-sonnet-4.5',
              public_catalog: true,
              callable: true,
              generation_capabilities: { chat: true, video: false },
              customer_pricing: {
                currency: 'CNY',
                unit: 'nanounits_per_million_tokens',
                prompt_rate: '21500000000',
                completion_rate: '107500000000',
                cached_prompt_rate: '2150000000',
              },
              catalog: {
                name: 'Claude Sonnet 4.5',
                context_length: 200000,
                input_modalities: ['text', 'image'],
                output_modalities: ['text'],
                supported_parameters: ['tools', 'reasoning'],
              },
            },
            {
              id: 'openai/text-embedding-3-small',
              public_catalog: true,
              callable: true,
              generation_capabilities: { chat: false, video: false },
              customer_pricing: {
                currency: 'CNY',
                unit: 'nanounits_per_million_tokens',
                prompt_rate: '140000000',
                completion_rate: '0',
              },
              catalog: {
                name: 'Text Embedding 3 Small',
                context_length: 8192,
                input_modalities: ['text'],
                output_modalities: ['embeddings'],
                supported_parameters: [],
              },
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    );

    const context = stubDashboardContext();
    const router = createMemoryRouter(
      [
        {
          path: '/',
          element: <Outlet context={context} />,
          children: [{ path: 'pricing', element: <PublicPricingRoute /> }],
        },
      ],
      { initialEntries: ['/pricing'] },
    );

    const { container } = render(<RouterProvider router={router} />);

    await waitFor(() => {
      expect(screen.getByText('Claude Sonnet 4.5')).toBeTruthy();
    });
    expect(screen.getByText('Text Embedding 3 Small')).toBeTruthy();
    expect(screen.getByText('¥21.50')).toBeTruthy();
    expect(screen.getByText('¥107.50')).toBeTruthy();
    expect(screen.getByText('¥2.15')).toBeTruthy();
    expect(screen.getByText(/CNY/)).toBeTruthy();
    expect(container.querySelector('select')).toBeNull();

    const user = userEvent.setup();
    const search = screen.getByLabelText(/Search models/i);
    await user.type(search, 'nonexistent-model');
    expect(screen.getByText(/No matching models/i)).toBeTruthy();

    await user.click(screen.getAllByRole('button', { name: /Clear filters/i })[0]);
    expect(screen.getByText('Claude Sonnet 4.5')).toBeTruthy();
  });

  it('shows Dashboard action when signed in without redirecting away', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({
          billing_mode: 'credits',
          data: [
            {
              id: 'openai/gpt-4o-mini',
              public_catalog: true,
              callable: true,
              generation_capabilities: { chat: true, video: false },
              customer_unit_pricing: {
                definition_revision: 'rev-1',
                unit_name: 'Credits',
                display_precision: 2,
                atoms_per_unit: '1000000000',
                prompt_rate: '150000000',
                completion_rate: '600000000',
              },
              catalog: {
                name: 'GPT-4o mini',
                context_length: 128000,
                input_modalities: ['text'],
                output_modalities: ['text'],
                supported_parameters: ['tools'],
              },
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    );

    const context = stubDashboardContext({
      token: 'niu-browser-member-session',
      workspaces: [
        {
          id: 'ws-1',
          slug: 'default',
          name: 'Default',
          organization_id: 'org-1',
          organization_name: 'Acme',
        },
      ],
    });

    const router = createMemoryRouter(
      [
        {
          path: '/',
          element: <Outlet context={context} />,
          children: [{ path: 'pricing', element: <PublicPricingRoute /> }],
        },
      ],
      { initialEntries: ['/pricing'] },
    );

    render(<RouterProvider router={router} />);

    await waitFor(() => {
      expect(screen.getByText('GPT-4o mini')).toBeTruthy();
    });
    const dashboardLink = screen.getByRole('link', { name: 'Dashboard' });
    expect(dashboardLink.getAttribute('href')).toBe('/workspaces/default/');
  });
});

import { useDashboardContext } from '@/shell/dashboard-context';
import PresetKeyDialog from './PresetKeyDialog';
import type { PresetKeyConnectResponse } from '../api';
import type { ProviderPreset } from '../provider-presets';

/**
 * Single-field preset API key dialog (signed design A1 · screen 02).
 * Server resolves preset endpoint and protocol; never prompts for name,
 * format, endpoint, enablement, import, price, or route.
 */
export default function ProviderConnectDialog({
  preset,
  providerId,
  onClose,
  onCloseAutoFocus,
  onSaved,
}: {
  preset: ProviderPreset;
  providerId?: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onSaved: (result: PresetKeyConnectResponse) => void;
}) {
  const { token, refreshWorkspace } = useDashboardContext();

  return (
    <PresetKeyDialog
      mode="connect"
      preset={preset}
      providerId={providerId}
      token={token}
      onClose={onClose}
      onCloseAutoFocus={onCloseAutoFocus}
      onComplete={result => {
        onSaved(result);
        void refreshWorkspace().catch(() => {
          /* Workspace refresh tracks its own session/catalog state. */
        });
      }}
    />
  );
}

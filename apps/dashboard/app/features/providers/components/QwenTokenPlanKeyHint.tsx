import { Alert, AlertDescription } from '@/components/ui/alert';
import { useLocale } from '@/shell/ui-locale';
import { isQwenTokenPlanKeyMismatch, qwenTokenPlanEndpointFor } from '../provider-presets';

export function QwenTokenPlanKeyHint({
  apiKey,
  apiBase,
  integrationOrPresetId,
}: {
  apiKey: string;
  apiBase?: string | null;
  integrationOrPresetId?: string | null;
}) {
  const { t } = useLocale();
  if (!isQwenTokenPlanKeyMismatch(apiKey, apiBase, integrationOrPresetId)) {
    return null;
  }
  const suggestedEndpoint = qwenTokenPlanEndpointFor(apiBase, integrationOrPresetId);
  return (
    <Alert role="status">
      <AlertDescription className="text-xs leading-relaxed">
        {t(
          'sk-sp- is a Qwen Token Plan key (personal interactive use only, not API resale). Use ',
          'sk-sp- 为千问 Token Plan 密钥（仅限交互式自用，不可多租户中转），请将接口地址改为 ',
        )}
        <span className="font-mono break-all">{suggestedEndpoint}</span>
        {t('.', '。')}
      </AlertDescription>
    </Alert>
  );
}

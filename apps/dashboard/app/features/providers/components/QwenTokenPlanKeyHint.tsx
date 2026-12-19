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
    <p
      role="status"
      className="rounded-[var(--radius-panel)] border border-warning/40 bg-warning/10 px-3 py-2 text-xs leading-relaxed text-foreground"
    >
      {t(
        'Keys starting with sk-sp- belong to a Qwen Token Plan subscription (for compliant interactive coding/agent self-use only, not pay-as-you-go multi-tenant API resale) and will be rejected by the pay-as-you-go endpoint. For compliant self-use, expand connection settings and switch the API base URL to ',
        '以 sk-sp- 开头的密钥属于千问 Token Plan 订阅套餐（仅限合规交互式编程/Agent 自用，不可用于按量付费多租户 API 中转），在按量付费接口地址上会鉴权失败。如为合规自用，请展开连接设置并将接口地址改为 ',
      )}
      <span className="font-mono break-all">{suggestedEndpoint}</span>
      {t('.', '。')}
    </p>
  );
}

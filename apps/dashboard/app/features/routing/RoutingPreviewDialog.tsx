import { useState, type RefObject } from 'react';
import { IconChevronDown, IconPlayerPlay } from '@tabler/icons-react';
import type {
  NiuAdminClient,
  WorkspaceModelPool,
  WorkspacePoolPreview,
  WorkspacePoolPreviewContext,
} from '@niu-io/sdk';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useLocale } from '@/shell/ui-locale';
import { formatModelAlias } from '../agent-review/shared';

type PreviewProtocol = WorkspacePoolPreviewContext['protocol'];

const PROTOCOL_OPTIONS: Array<{ value: PreviewProtocol; label: string }> = [
  { value: 'chat', label: 'Chat Completions (/v1/chat/completions)' },
  { value: 'responses', label: 'Responses (/v1/responses)' },
  { value: 'messages', label: 'Anthropic Messages (/v1/messages)' },
  { value: 'generate_content', label: 'Gemini GenerateContent (/v1beta/models/...)' },
  { value: 'embeddings', label: 'Embeddings (/v1/embeddings)' },
];

const OUTCOME_LABELS: Record<string, [string, string]> = {
  candidates: ['Candidates matched', '已匹配候选模型'],
  pool_disabled: ['Policy disabled', '策略已停用'],
  default_reject: ['Rejected by default rule', '被默认规则拒绝'],
  no_eligible_candidates: ['No eligible candidates', '无可用候选模型'],
};

const SELECTION_BASIS_LABELS: Record<string, [string, string]> = {
  priority_weight: ['Priority & weight', '优先级与权重'],
  customer_price: ['Customer price', '按客户售价'],
  priority_weight_fallback: ['Priority & weight (fallback)', '回退至优先级与权重'],
  auto_context: ['Auto context match', 'Auto 上下文匹配'],
  auto_decider_required: ['Auto decider required', '需调用 Auto 决策器'],
  auto_rejected: ['Auto rejected', 'Auto 拒绝'],
  not_evaluated: ['Not evaluated', '未评估'],
};

const FALLBACK_REASON_LABELS: Record<string, [string, string]> = {
  no_comparable_customer_price: ['No comparable customer price is available.', '暂无可比较的客户售价。'],
  billing_mode_not_comparable: ['Billing modes cannot be compared by price.', '当前计费模式不支持按价格比较。'],
  no_compatible_path: ['No execution path matched this request.', '没有匹配当前请求的执行路径。'],
  no_decider: ['No Auto decider model is configured.', '未配置 Auto 决策模型。'],
  decider_abstained: ['The Auto decider abstained from choosing a path.', 'Auto 决策器未选出明确路径。'],
  decider_failed: ['The Auto decider failed to respond.', 'Auto 决策器调用失败。'],
  decider_cancelled: ['The Auto decider request was cancelled.', 'Auto 决策器请求已取消。'],
};

const EXCLUSION_REASON_LABELS: Record<string, [string, string]> = {
  disabled: ['Disabled', '已停用'],
  candidate_disabled: ['Disabled in policy', '策略中已停用'],
  not_granted: ['Not granted to workspace', '未授权给当前工作空间'],
  no_grant: ['Not granted to workspace', '未授权给当前工作空间'],
  protocol_unsupported: ['Protocol unsupported', '不支持此协议'],
  unsupported_protocol: ['Protocol unsupported', '不支持此协议'],
  capability_unsupported: ['Missing required capability', '不支持所需能力'],
  unsupported_capability: ['Missing required capability', '不支持所需能力'],
  streaming_unsupported: ['Streaming unsupported', '不支持流式输出'],
  tools_unsupported: ['Tool calls unsupported', '不支持工具调用'],
  vision_unsupported: ['Image input unsupported', '不支持图像输入'],
  structured_output_unsupported: ['Structured output unsupported', '不支持结构化输出'],
  reasoning_unsupported: ['Reasoning unsupported', '不支持深度推理'],
  unavailable: ['Unavailable', '当前不可用'],
  no_healthy_source: ['No healthy provider source', '无可用供应商渠道'],
  missing_selling_price: ['Missing selling price', '缺少客户售价'],
  not_in_path: ['Not in matched path', '不在匹配的执行路径中'],
  excluded_by_rule: ['Excluded by rule', '被路由规则排除'],
};

function humanizeReason(value: string, dict: Record<string, [string, string]>, t: (en: string, zh: string) => string): string {
  const mapped = dict[value];
  if (mapped) return t(mapped[0], mapped[1]);
  return value.replace(/[_-]+/g, ' ');
}

export default function RoutingPreviewDialog({
  open,
  onOpenChange,
  triggerRef,
  client,
  workspace,
  pool,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  triggerRef: RefObject<HTMLButtonElement | null>;
  client: NiuAdminClient;
  workspace: string;
  pool: WorkspaceModelPool;
}) {
  const { t } = useLocale();
  const [protocol, setProtocol] = useState<PreviewProtocol>('chat');
  const [streaming, setStreaming] = useState(false);
  const [tools, setTools] = useState(false);
  const [vision, setVision] = useState(false);
  const [structuredOutput, setStructuredOutput] = useState(false);
  const [reasoning, setReasoning] = useState(false);
  const [task, setTask] = useState('');
  const [stage, setStage] = useState('');
  const [running, setRunning] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<WorkspacePoolPreview | null>(null);

  const isAuto = pool.strategy?.mode === 'auto';
  const isEmbeddings = protocol === 'embeddings';

  async function runPreview() {
    setRunning(true);
    setError('');
    try {
      const context: WorkspacePoolPreviewContext = {
        protocol,
        ...(!isEmbeddings ? {
          streaming,
          tools,
          vision,
          structured_output: structuredOutput,
          reasoning,
        } : {}),
        ...(task.trim() ? { task: task.trim() } : {}),
        ...(stage.trim() ? { stage: stage.trim() } : {}),
      };
      const response = await client.previewWorkspaceReviewPool(workspace, pool, context);
      setResult(response.data);
    } catch (reason) {
      setError(
        reason instanceof Error && reason.message
          ? reason.message
          : t('Could not run routing preview. Check the simulated request traits and try again.', '无法运行路由预览，请检查模拟请求条件后重试。'),
      );
    } finally {
      setRunning(false);
    }
  }

  const simulation = result?.simulation;
  const protocolLabel =
    PROTOCOL_OPTIONS.find((item) => item.value === protocol)?.label ?? protocol;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="sm:max-w-2xl"
        onCloseAutoFocus={(event) => {
          if (triggerRef.current?.isConnected) {
            event.preventDefault();
            triggerRef.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{t('Test routing policy', '测试路由策略')}</DialogTitle>
          <DialogDescription>
            {t(
              'Simulate how this policy matches rules and ranks candidates for a hypothetical request. No model is called and no charge is incurred.',
              '模拟此路由策略在指定请求条件下的规则匹配与候选排序。不会发起真实模型调用，也不会产生费用。',
            )}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <div className="grid gap-2">
            <Label>{t('Protocol', '协议')}</Label>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="outline" className="w-full justify-between font-normal">
                  <span className="truncate">{protocolLabel}</span>
                  <IconChevronDown size={15} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                <DropdownMenuRadioGroup
                  value={protocol}
                  onValueChange={(value) => {
                    setProtocol(value as PreviewProtocol);
                    setResult(null);
                    setError('');
                  }}
                >
                  {PROTOCOL_OPTIONS.map((option) => (
                    <DropdownMenuRadioItem key={option.value} value={option.value}>
                      {option.label}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>

          {!isEmbeddings && (
            <div className="grid gap-2">
              <Label>{t('Simulated request traits', '模拟请求能力')}</Label>
              <div className="flex flex-wrap gap-x-5 gap-y-2.5 pt-0.5">
                <Label htmlFor="preview-streaming" className="flex items-center gap-2 text-sm font-normal cursor-pointer">
                  <Checkbox id="preview-streaming" checked={streaming} onCheckedChange={(value) => { setStreaming(Boolean(value)); setResult(null); setError(''); }} />
                  <span>{t('Streaming', '流式输出')}</span>
                </Label>
                <Label htmlFor="preview-tools" className="flex items-center gap-2 text-sm font-normal cursor-pointer">
                  <Checkbox id="preview-tools" checked={tools} onCheckedChange={(value) => { setTools(Boolean(value)); setResult(null); setError(''); }} />
                  <span>{t('Tool calls', '工具调用')}</span>
                </Label>
                <Label htmlFor="preview-vision" className="flex items-center gap-2 text-sm font-normal cursor-pointer">
                  <Checkbox id="preview-vision" checked={vision} onCheckedChange={(value) => { setVision(Boolean(value)); setResult(null); setError(''); }} />
                  <span>{t('Image input', '图像输入')}</span>
                </Label>
                <Label htmlFor="preview-structured" className="flex items-center gap-2 text-sm font-normal cursor-pointer">
                  <Checkbox id="preview-structured" checked={structuredOutput} onCheckedChange={(value) => { setStructuredOutput(Boolean(value)); setResult(null); setError(''); }} />
                  <span>{t('Structured output', '结构化输出')}</span>
                </Label>
                <Label htmlFor="preview-reasoning" className="flex items-center gap-2 text-sm font-normal cursor-pointer">
                  <Checkbox id="preview-reasoning" checked={reasoning} onCheckedChange={(value) => { setReasoning(Boolean(value)); setResult(null); setError(''); }} />
                  <span>{t('Reasoning', '深度推理')}</span>
                </Label>
              </div>
            </div>
          )}

          {isAuto && (
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="grid gap-2">
                <Label htmlFor="routing-preview-task">{t('Task token (optional)', '任务标识（可选）')}</Label>
                <Input
                  id="routing-preview-task"
                  value={task}
                  onChange={(event) => { setTask(event.target.value); setResult(null); setError(''); }}
                  placeholder={t('e.g. coding', '例如 coding')}
                  maxLength={64}
                />
              </div>
              <div className="grid gap-2">
                <Label htmlFor="routing-preview-stage">{t('Stage token (optional)', '阶段标识（可选）')}</Label>
                <Input
                  id="routing-preview-stage"
                  value={stage}
                  onChange={(event) => { setStage(event.target.value); setResult(null); setError(''); }}
                  placeholder={t('e.g. implementation', '例如 implementation')}
                  maxLength={64}
                />
              </div>
            </div>
          )}

          {error && (
            <Alert variant="destructive">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          {simulation && (
            <div className="space-y-3 rounded-[var(--radius-panel)] bg-muted/45 p-4">
              <div className="flex flex-wrap items-center gap-2">
                <Badge variant={simulation.outcome === 'candidates' ? 'secondary' : 'outline'}>
                  {OUTCOME_LABELS[simulation.outcome]
                    ? t(OUTCOME_LABELS[simulation.outcome][0], OUTCOME_LABELS[simulation.outcome][1])
                    : simulation.outcome}
                </Badge>
                {simulation.selection_basis && (
                  <Badge variant="outline">
                    {SELECTION_BASIS_LABELS[simulation.selection_basis]
                      ? t(SELECTION_BASIS_LABELS[simulation.selection_basis][0], SELECTION_BASIS_LABELS[simulation.selection_basis][1])
                      : simulation.selection_basis}
                  </Badge>
                )}
                {simulation.matched_rule && (
                  <Badge variant="outline">
                    {t('Rule:', '命中规则：')} {simulation.matched_rule}
                  </Badge>
                )}
                {simulation.selected_candidate && (
                  <Badge variant="secondary">
                    {t('Selected:', '首选：')} {simulation.selected_candidate}
                  </Badge>
                )}
                {simulation.selected_path && (
                  <Badge variant="secondary">
                    {t('Path:', '路径：')} {simulation.selected_path}
                  </Badge>
                )}
              </div>
              {simulation.fallback_reason && (
                <p className="text-xs text-muted-foreground">
                  {t('Fallback reason:', '回退原因：')}{' '}
                  <span>{humanizeReason(simulation.fallback_reason, FALLBACK_REASON_LABELS, t)}</span>
                </p>
              )}
              {simulation.candidates.length > 0 ? (
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t('Model', '模型')}</TableHead>
                      <TableHead>{t('Eligibility', '可用性')}</TableHead>
                      <TableHead className="text-right">{t('Selection share', '权重占比')}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {simulation.candidates.map((candidate) => (
                      <TableRow key={candidate.alias}>
                        <TableCell>{formatModelAlias(candidate.alias)}</TableCell>
                        <TableCell>
                          {candidate.eligible ? (
                            <Badge variant="secondary">{t('Eligible', '符合条件')}</Badge>
                          ) : (
                            <span className="text-xs text-muted-foreground">
                              {candidate.exclusion_reason
                                ? humanizeReason(candidate.exclusion_reason, EXCLUSION_REASON_LABELS, t)
                                : t('Excluded', '已排除')}
                            </span>
                          )}
                        </TableCell>
                        <TableCell className="text-right tabular-nums text-xs">
                          {candidate.selection_weight.denominator > 0
                            ? `${candidate.selection_weight.numerator}/${candidate.selection_weight.denominator}`
                            : '0'}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              ) : (
                <p className="text-sm text-muted-foreground">
                  {t('No candidates matched this simulated request.', '没有候选模型匹配此模拟请求。')}
                </p>
              )}
            </div>
          )}
        </div>

        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
            {t('Close', '关闭')}
          </Button>
          <Button type="button" disabled={running} onClick={() => void runPreview()}>
            <IconPlayerPlay size={15} aria-hidden="true" />
            <span>{running ? t('Testing…', '测试中…') : t('Run preview', '运行预览')}</span>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

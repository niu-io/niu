import { useState, type ChangeEvent, type FormEvent } from 'react';
import { IconChevronDown, IconPlus, IconScale, IconTrash } from '@tabler/icons-react';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Textarea } from '@/components/ui/textarea';
import { money } from '@/lib/money';
import { notifyFundingChanged } from '@/shell/payment-readiness';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';

export type SystemOneQuestionType = 'noul' | 'choice' | 'score' | 'box';
export type SystemOneAssetFormat = 'png' | 'jpg' | 'jpeg';

export type ChoiceCriterionRow = {
  id: string;
  key: string;
  description: string;
};

export type NamedQuestionRow = {
  id: string;
  name: string;
  type: SystemOneQuestionType;
  instructions: string;
  noulTrue: string;
  noulFalse: string;
  choiceOptions: ChoiceCriterionRow[];
  scoreLevels: string[];
  extraJson: string;
};

export type ImageAssetRow = {
  id: string;
  placeholder: string;
  format: SystemOneAssetFormat;
  dataBase64: string;
};

type SystemOneResult = {
  httpStatus: number;
  ok: boolean;
  attemptId: string | null;
  operationId: string | null;
  model: string | null;
  answers: Record<string, unknown> | null;
  rawBody: string;
  inputTokens: number | null;
  outputTokens: number | null;
  costNanos: string | null;
  costCurrency: string | null;
  elapsedMs: number;
};

const QUESTION_TYPES: Array<{ value: SystemOneQuestionType; labelEn: string; labelZh: string }> = [
  { value: 'noul', labelEn: 'Noul (yes/no probability)', labelZh: 'Noul（是/否概率）' },
  { value: 'choice', labelEn: 'Choice (select option)', labelZh: 'Choice（单选分类）' },
  { value: 'score', labelEn: 'Score (ordered levels)', labelZh: 'Score（有序评分）' },
  { value: 'box', labelEn: 'Box (image region)', labelZh: 'Box（图像定位）' },
];

const ASSET_FORMATS: Array<{ value: SystemOneAssetFormat; labelEn: string; labelZh: string }> = [
  { value: 'png', labelEn: 'PNG', labelZh: 'PNG' },
  { value: 'jpg', labelEn: 'JPG', labelZh: 'JPG' },
  { value: 'jpeg', labelEn: 'JPEG', labelZh: 'JPEG' },
];

export function isSystemOneModelId(modelId: string, provider?: string | null): boolean {
  const idLower = modelId.toLowerCase();
  const provLower = (provider ?? '').toLowerCase();
  return (
    provLower === 'typesafe' ||
    idLower.startsWith('typesafe/') ||
    idLower.startsWith('jev-') ||
    idLower.includes('/jev-')
  );
}

function parseMaybeStructuredValue(raw: string): unknown {
  const trimmed = raw.trim();
  if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
    try {
      return JSON.parse(trimmed);
    } catch {
      return trimmed;
    }
  }
  return trimmed;
}

function parseOptionalJsonObject(raw: string, fieldLabel: string): Record<string, unknown> | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error(`${fieldLabel} must be valid JSON.`);
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(`${fieldLabel} must be a JSON object.`);
  }
  return parsed as Record<string, unknown>;
}

/**
 * Build an official TypeSafe System One request payload and optional native headers
 * per https://docs.typesafe.ai/api/system-one and https://docs.typesafe.ai/primitives.
 */
export function buildSystemOnePayload(input: {
  model: string;
  stateInput: string;
  questions: NamedQuestionRow[];
  assets: ImageAssetRow[];
  longContext: boolean;
  topLevelExtraJson: string;
}): { body: Record<string, unknown>; headers: Record<string, string> } {
  const trimmedState = input.stateInput.trim();
  if (!trimmedState) {
    throw new Error('Enter the shared state text, JSON object, or JSON array to evaluate.');
  }
  const parsedState = parseMaybeStructuredValue(trimmedState);

  const questionsObj: Record<string, Record<string, unknown>> = {};
  let usesImages = false;

  for (const row of input.questions) {
    const key = row.name.trim();
    if (!key) {
      throw new Error('Each named question requires a non-empty question ID.');
    }
    if (Object.hasOwn(questionsObj, key)) {
      throw new Error(`Duplicate question name: ${key}`);
    }

    const qObj: Record<string, unknown> = { type: row.type };
    const trimmedInstructions = row.instructions.trim();
    if (trimmedInstructions) {
      qObj.instructions = parseMaybeStructuredValue(trimmedInstructions);
    } else if (row.type === 'noul' || row.type === 'box') {
      throw new Error(`Question "${key}" requires instructions.`);
    }

    if (row.type === 'noul') {
      const trueVal = row.noulTrue.trim();
      const falseVal = row.noulFalse.trim();
      if (trueVal || falseVal) {
        const criteria: Record<string, unknown> = {};
        if (trueVal) criteria.true = parseMaybeStructuredValue(trueVal);
        if (falseVal) criteria.false = parseMaybeStructuredValue(falseVal);
        qObj.criteria = criteria;
      }
    } else if (row.type === 'choice') {
      const criteria: Record<string, unknown> = {};
      for (const opt of row.choiceOptions) {
        const optKey = opt.key.trim();
        if (!optKey) continue;
        const desc = opt.description.trim();
        criteria[optKey] = desc ? parseMaybeStructuredValue(desc) : null;
      }
      const count = Object.keys(criteria).length;
      if (count < 1 || count > 255) {
        throw new Error(`Choice question "${key}" requires between 1 and 255 criteria options.`);
      }
      qObj.criteria = criteria;
    } else if (row.type === 'score') {
      const levels = row.scoreLevels
        .map(level => level.trim())
        .filter(Boolean)
        .map(parseMaybeStructuredValue);
      if (levels.length < 1 || levels.length > 10) {
        throw new Error(`Score question "${key}" requires between 1 and 10 ordered criteria levels.`);
      }
      qObj.criteria = levels;
    } else if (row.type === 'box') {
      usesImages = true;
    }

    const extraQuestionFields = parseOptionalJsonObject(
      row.extraJson,
      `Question "${key}" native extensions`,
    );
    if (extraQuestionFields) {
      for (const [extKey, extVal] of Object.entries(extraQuestionFields)) {
        if (extKey !== 'type') {
          qObj[extKey] = extVal;
        }
      }
    }

    questionsObj[key] = qObj;
  }

  if (Object.keys(questionsObj).length === 0) {
    throw new Error('Add at least one named question.');
  }

  const body: Record<string, unknown> = {
    model: input.model,
    state: parsedState,
    questions: questionsObj,
  };

  const assetsObj: Record<string, Record<string, unknown>> = {};
  for (const asset of input.assets) {
    const placeholder = asset.placeholder.trim();
    const b64 = asset.dataBase64.trim();
    if (!placeholder && !b64) continue;
    if (!placeholder || !b64) {
      throw new Error('Each image asset requires both a placeholder key and base64 image data.');
    }
    assetsObj[placeholder] = {
      type: 'image',
      format: asset.format,
      data_base64: b64,
    };
  }
  if (Object.keys(assetsObj).length > 0) {
    body.assets = assetsObj;
    usesImages = true;
  }

  const topExtra = parseOptionalJsonObject(input.topLevelExtraJson, 'Native request extensions');
  if (topExtra) {
    for (const [extKey, extVal] of Object.entries(topExtra)) {
      if (extKey !== 'model' && extKey !== 'state' && extKey !== 'questions') {
        body[extKey] = extVal;
      }
    }
  }

  const headers: Record<string, string> = {};
  if (usesImages) {
    headers['TypeSafe-Danger-Zone-Images'] = 'true';
  }
  if (input.longContext) {
    headers['TypeSafe-Danger-Zone-Long-Context'] = 'true';
  }

  return { body, headers };
}

function createDefaultQuestion(index: number, type: SystemOneQuestionType = 'noul'): NamedQuestionRow {
  return {
    id: `q-${Date.now()}-${index}`,
    name: index === 1 ? 'is_ok' : `question_${index}`,
    type,
    instructions: '',
    noulTrue: '',
    noulFalse: '',
    choiceOptions: [
      { id: `opt-${index}-1`, key: 'option_a', description: '' },
      { id: `opt-${index}-2`, key: 'option_b', description: '' },
    ],
    scoreLevels: ['Low', 'Medium', 'High'],
    extraJson: '',
  };
}

function renderTypedAnswerValue(raw: unknown): { typeBadge: string; summary: string; detail: string | null } {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { typeBadge: 'raw', summary: typeof raw === 'string' ? raw : JSON.stringify(raw), detail: null };
  }
  const ans = raw as Record<string, unknown>;
  const type = typeof ans.type === 'string' ? ans.type : 'unknown';

  if (type === 'noul' && typeof ans.noul === 'number') {
    return {
      typeBadge: 'noul',
      summary: `${ans.noul.toFixed(4)} (${(ans.noul * 100).toFixed(1)}%)`,
      detail: null,
    };
  }
  if (type === 'choice' && typeof ans.choice === 'string') {
    const conf = typeof ans.confidence === 'number' ? ` · conf ${(ans.confidence * 100).toFixed(1)}%` : '';
    const probs =
      ans.probabilities && typeof ans.probabilities === 'object' && !Array.isArray(ans.probabilities)
        ? Object.entries(ans.probabilities as Record<string, unknown>)
            .map(([k, v]) => `${k}: ${typeof v === 'number' ? v.toFixed(3) : String(v)}`)
            .join(', ')
        : null;
    return {
      typeBadge: 'choice',
      summary: `${ans.choice}${conf}`,
      detail: probs,
    };
  }
  if (type === 'score' && typeof ans.score === 'number') {
    const conf = typeof ans.confidence === 'number' ? ` · conf ${(ans.confidence * 100).toFixed(1)}%` : '';
    const probs =
      ans.probabilities && typeof ans.probabilities === 'object' && !Array.isArray(ans.probabilities)
        ? Object.entries(ans.probabilities as Record<string, unknown>)
            .map(([k, v]) => {
              const legendLabel =
                ans.legend && typeof ans.legend === 'object' && !Array.isArray(ans.legend)
                  ? (ans.legend as Record<string, unknown>)[k]
                  : undefined;
              const prefix = legendLabel ? `${k} (${String(legendLabel)})` : k;
              return `${prefix}: ${typeof v === 'number' ? v.toFixed(3) : String(v)}`;
            })
            .join(', ')
        : null;
    return {
      typeBadge: 'score',
      summary: `${ans.score.toFixed(3)}${conf}`,
      detail: probs,
    };
  }
  if (type === 'box' && ans.box && typeof ans.box === 'object' && !Array.isArray(ans.box)) {
    const b = ans.box as Record<string, unknown>;
    const conf = typeof ans.confidence === 'number' ? ` · conf ${(ans.confidence * 100).toFixed(1)}%` : '';
    return {
      typeBadge: 'box',
      summary: `top=${String(b.top)}, left=${String(b.left)}, bottom=${String(b.bottom)}, right=${String(b.right)}${conf}`,
      detail: null,
    };
  }
  return { typeBadge: type, summary: JSON.stringify(raw), detail: null };
}

export default function SystemOnePanel({
  model,
  apiKey,
  keyId,
  disabled,
  disabledReason,
}: {
  model: string;
  apiKey: string;
  keyId?: string;
  disabled?: boolean;
  disabledReason?: string;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const isZh = locale === 'zh-CN';
  const [stateInput, setStateInput] = useState('');
  const [questions, setQuestions] = useState<NamedQuestionRow[]>(() => [createDefaultQuestion(1, 'noul')]);
  const [assets, setAssets] = useState<ImageAssetRow[]>([]);
  const [longContext, setLongContext] = useState(false);
  const [topLevelExtraJson, setTopLevelExtraJson] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<SystemOneResult | null>(null);

  function addQuestion() {
    setQuestions(current => [...current, createDefaultQuestion(current.length + 1, 'noul')]);
  }

  function updateQuestion(id: string, patch: Partial<NamedQuestionRow>) {
    setQuestions(current => current.map(row => (row.id === id ? { ...row, ...patch } : row)));
    setError('');
  }

  function removeQuestion(id: string) {
    setQuestions(current => (current.length > 1 ? current.filter(row => row.id !== id) : current));
  }

  function addChoiceOption(questionId: string) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId
          ? {
              ...row,
              choiceOptions: [
                ...row.choiceOptions,
                { id: `opt-${Date.now()}-${row.choiceOptions.length + 1}`, key: `option_${row.choiceOptions.length + 1}`, description: '' },
              ],
            }
          : row,
      ),
    );
  }

  function updateChoiceOption(questionId: string, optionId: string, patch: Partial<ChoiceCriterionRow>) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId
          ? {
              ...row,
              choiceOptions: row.choiceOptions.map(opt => (opt.id === optionId ? { ...opt, ...patch } : opt)),
            }
          : row,
      ),
    );
    setError('');
  }

  function removeChoiceOption(questionId: string, optionId: string) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId && row.choiceOptions.length > 1
          ? { ...row, choiceOptions: row.choiceOptions.filter(opt => opt.id !== optionId) }
          : row,
      ),
    );
  }

  function addScoreLevel(questionId: string) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId && row.scoreLevels.length < 10
          ? { ...row, scoreLevels: [...row.scoreLevels, `Level ${row.scoreLevels.length}`] }
          : row,
      ),
    );
  }

  function updateScoreLevel(questionId: string, levelIndex: number, value: string) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId
          ? { ...row, scoreLevels: row.scoreLevels.map((lvl, i) => (i === levelIndex ? value : lvl)) }
          : row,
      ),
    );
    setError('');
  }

  function removeScoreLevel(questionId: string, levelIndex: number) {
    setQuestions(current =>
      current.map(row =>
        row.id === questionId && row.scoreLevels.length > 1
          ? { ...row, scoreLevels: row.scoreLevels.filter((_, i) => i !== levelIndex) }
          : row,
      ),
    );
  }

  function addImageAsset() {
    setAssets(current => [
      ...current,
      { id: `asset-${Date.now()}-${current.length + 1}`, placeholder: `photo_${current.length + 1}`, format: 'png', dataBase64: '' },
    ]);
  }

  function updateImageAsset(id: string, patch: Partial<ImageAssetRow>) {
    setAssets(current => current.map(row => (row.id === id ? { ...row, ...patch } : row)));
    setError('');
  }

  function removeImageAsset(id: string) {
    setAssets(current => current.filter(row => row.id !== id));
  }

  function handleAssetFileChange(assetId: string, event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (!file) return;
    const format: SystemOneAssetFormat = file.type === 'image/jpeg' ? 'jpeg' : 'png';
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = typeof reader.result === 'string' ? reader.result : '';
      const comma = dataUrl.indexOf(',');
      const base64 = comma >= 0 ? dataUrl.slice(comma + 1) : dataUrl;
      updateImageAsset(assetId, { format, dataBase64: base64 });
    };
    reader.readAsDataURL(file);
  }

  async function submitDecision(event: FormEvent) {
    event.preventDefault();
    if (busy || disabled || !apiKey || !model) return;
    let built: { body: Record<string, unknown>; headers: Record<string, string> };
    try {
      built = buildSystemOnePayload({
        model,
        stateInput,
        questions,
        assets,
        longContext,
        topLevelExtraJson,
      });
    } catch (validationErr) {
      setError(validationErr instanceof Error ? validationErr.message : uiT('Invalid System One request.', 'System One 请求参数无效。'));
      return;
    }

    setBusy(true);
    setError('');
    const started = performance.now();
    try {
      const response = await fetch('/v1/systemone', {
        method: 'POST',
        headers: {
          authorization: `Bearer ${apiKey}`,
          'content-type': 'application/json',
          accept: 'application/json',
          ...(keyId ? { 'x-niu-key-id': keyId } : {}),
          ...built.headers,
        },
        body: JSON.stringify(built.body),
      });
      const rawBody = await response.text();
      const elapsedMs = Math.round(performance.now() - started);
      let parsed: Record<string, unknown> | null = null;
      try {
        const value = JSON.parse(rawBody);
        if (value && typeof value === 'object' && !Array.isArray(value)) {
          parsed = value as Record<string, unknown>;
        }
      } catch {
        parsed = null;
      }
      const usageObj =
        parsed?.usage && typeof parsed.usage === 'object' && !Array.isArray(parsed.usage)
          ? (parsed.usage as Record<string, unknown>)
          : null;
      const inputTokens =
        typeof usageObj?.input_tokens === 'number'
          ? usageObj.input_tokens
          : typeof usageObj?.prompt_tokens === 'number'
            ? usageObj.prompt_tokens
            : null;
      const outputTokens =
        typeof usageObj?.output_tokens === 'number'
          ? usageObj.output_tokens
          : typeof usageObj?.completion_tokens === 'number'
            ? usageObj.completion_tokens
            : null;
      const answersObj =
        parsed?.answers && typeof parsed.answers === 'object' && !Array.isArray(parsed.answers)
          ? (parsed.answers as Record<string, unknown>)
          : null;

      if (response.ok) {
        notifyFundingChanged();
      }
      setResult({
        httpStatus: response.status,
        ok: response.ok,
        attemptId: response.headers.get('x-niu-attempt-id'),
        operationId: response.headers.get('x-niu-operation-id'),
        model: typeof parsed?.model === 'string' ? parsed.model : null,
        answers: answersObj,
        rawBody,
        inputTokens,
        outputTokens,
        costNanos: response.headers.get('x-niu-cost-nanos'),
        costCurrency: response.headers.get('x-niu-cost-currency'),
        elapsedMs,
      });
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : uiT('Could not reach System One endpoint.', '无法连接 System One 接口。'));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section
      aria-label={uiT('Structured judgment (System One)', '结构化判断（System One）')}
      className="mx-auto w-full max-w-3xl space-y-5 p-4"
    >
      <header className="space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          <IconScale size={18} aria-hidden="true" />
          <h2 className="text-base font-semibold">{uiT('Structured judgment (System One)', '结构化判断（System One）')}</h2>
          <Badge variant="secondary" className="font-mono text-xs">{model}</Badge>
        </div>
        <p className="text-sm text-muted-foreground">
          {uiT(
            'Submits native non-streaming POST /v1/systemone requests with typed questions (noul, choice, score, box). Shared state input is billed once across all named questions.',
            '以官方原生非流式契约提交 POST /v1/systemone（支持 noul / choice / score / box 题型与原生扩展）。共享状态输入在全部具名问题间仅计费一次。',
          )}
        </p>
      </header>

      {disabledReason && (
        <Alert variant="destructive">
          <AlertDescription>{disabledReason}</AlertDescription>
        </Alert>
      )}

      <form onSubmit={event => void submitDecision(event)} className="space-y-4">
        <div className="space-y-2">
          <Label htmlFor="systemone-state">{uiT('Shared state (text, JSON object, or JSON array)', '共享状态（文本、JSON 对象或数组）')}</Label>
          <Textarea
            id="systemone-state"
            rows={4}
            value={stateInput}
            disabled={busy || disabled}
            placeholder={uiT('Paste the document, message, or JSON state to judge…', '粘贴需要评估的文档、消息或 JSON 状态…')}
            onChange={event => { setStateInput(event.target.value); setError(''); }}
          />
        </div>

        <div className="space-y-3">
          <div className="flex items-center justify-between gap-2">
            <Label>{uiT('Named questions', '具名问题')}</Label>
            <Button type="button" variant="outline" size="sm" disabled={busy || disabled} onClick={addQuestion}>
              <IconPlus size={14} aria-hidden="true" />
              {uiT('Add question', '添加问题')}
            </Button>
          </div>
          <div className="space-y-3">
            {questions.map((row, idx) => {
              const typeMeta = QUESTION_TYPES.find(item => item.value === row.type) ?? QUESTION_TYPES[0];
              return (
                <div key={row.id} className="space-y-3 rounded-lg border border-border/70 p-3.5">
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-[11rem_13rem_1fr_auto]">
                    <div className="space-y-1.5">
                      <Label htmlFor={`systemone-q-name-${idx}`} className="text-xs">{uiT('Question ID', '问题名称')}</Label>
                      <Input
                        id={`systemone-q-name-${idx}`}
                        value={row.name}
                        disabled={busy || disabled}
                        onChange={event => updateQuestion(row.id, { name: event.target.value })}
                      />
                    </div>
                    <div className="space-y-1.5">
                      <Label className="text-xs">{uiT('Primitive type', '问题类型')}</Label>
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            disabled={busy || disabled}
                            aria-label={uiF('Question type for {0}', [row.name || String(idx + 1)])}
                            className="h-9 w-full justify-between font-normal"
                          >
                            <span className="truncate">{isZh ? typeMeta.labelZh : typeMeta.labelEn}</span>
                            <IconChevronDown size={15} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="start" className="w-56">
                          <DropdownMenuRadioGroup
                            value={row.type}
                            onValueChange={val => updateQuestion(row.id, { type: val as SystemOneQuestionType })}
                          >
                            {QUESTION_TYPES.map(option => (
                              <DropdownMenuRadioItem key={option.value} value={option.value}>
                                {isZh ? option.labelZh : option.labelEn}
                              </DropdownMenuRadioItem>
                            ))}
                          </DropdownMenuRadioGroup>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </div>
                    <div className="space-y-1.5">
                      <Label htmlFor={`systemone-q-inst-${idx}`} className="text-xs">{uiT('Instructions', '判断说明（instructions）')}</Label>
                      <Input
                        id={`systemone-q-inst-${idx}`}
                        value={row.instructions}
                        disabled={busy || disabled}
                        placeholder={uiT('e.g. Is this message about billing?', '例如：该消息是否与账单有关？')}
                        onChange={event => updateQuestion(row.id, { instructions: event.target.value })}
                      />
                    </div>
                    <div className="flex items-end">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon"
                        disabled={busy || disabled || questions.length <= 1}
                        aria-label={uiF('Remove {0}', [row.name || String(idx + 1)])}
                        onClick={() => removeQuestion(row.id)}
                      >
                        <IconTrash size={15} aria-hidden="true" />
                      </Button>
                    </div>
                  </div>

                  {row.type === 'noul' && (
                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                      <div className="space-y-1.5">
                        <Label htmlFor={`systemone-noul-true-${idx}`} className="text-xs text-muted-foreground">
                          {uiT('Optional true criterion', '可选 true 标准')}
                        </Label>
                        <Input
                          id={`systemone-noul-true-${idx}`}
                          value={row.noulTrue}
                          disabled={busy || disabled}
                          placeholder={uiT('What counts as yes / true', '何种情况判定为是')}
                          onChange={event => updateQuestion(row.id, { noulTrue: event.target.value })}
                        />
                      </div>
                      <div className="space-y-1.5">
                        <Label htmlFor={`systemone-noul-false-${idx}`} className="text-xs text-muted-foreground">
                          {uiT('Optional false criterion', '可选 false 标准')}
                        </Label>
                        <Input
                          id={`systemone-noul-false-${idx}`}
                          value={row.noulFalse}
                          disabled={busy || disabled}
                          placeholder={uiT('What counts as no / false', '何种情况判定为否')}
                          onChange={event => updateQuestion(row.id, { noulFalse: event.target.value })}
                        />
                      </div>
                    </div>
                  )}

                  {row.type === 'choice' && (
                    <div className="space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <Label className="text-xs text-muted-foreground">{uiT('Choice options (criteria)', '可选项（criteria）')}</Label>
                        <Button type="button" variant="outline" size="sm" disabled={busy || disabled} onClick={() => addChoiceOption(row.id)}>
                          <IconPlus size={13} aria-hidden="true" />
                          {uiT('Add option', '添加选项')}
                        </Button>
                      </div>
                      <div className="space-y-2">
                        {row.choiceOptions.map((opt, optIdx) => (
                          <div key={opt.id} className="grid grid-cols-1 gap-2 sm:grid-cols-[10rem_1fr_auto]">
                            <Input
                              aria-label={uiF('Option key {0}', [String(optIdx + 1)])}
                              value={opt.key}
                              disabled={busy || disabled}
                              placeholder={uiT('Option key', '选项名')}
                              onChange={event => updateChoiceOption(row.id, opt.id, { key: event.target.value })}
                            />
                            <Input
                              aria-label={uiF('Option description {0}', [String(optIdx + 1)])}
                              value={opt.description}
                              disabled={busy || disabled}
                              placeholder={uiT('Description (optional)', '选项说明（选填）')}
                              onChange={event => updateChoiceOption(row.id, opt.id, { description: event.target.value })}
                            />
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              disabled={busy || disabled || row.choiceOptions.length <= 1}
                              aria-label={uiF('Remove option {0}', [opt.key || String(optIdx + 1)])}
                              onClick={() => removeChoiceOption(row.id, opt.id)}
                            >
                              <IconTrash size={14} aria-hidden="true" />
                            </Button>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}

                  {row.type === 'score' && (
                    <div className="space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <Label className="text-xs text-muted-foreground">{uiT('Ordered score levels (0 to 9)', '有序评分档位（从 0 起）')}</Label>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={busy || disabled || row.scoreLevels.length >= 10}
                          onClick={() => addScoreLevel(row.id)}
                        >
                          <IconPlus size={13} aria-hidden="true" />
                          {uiT('Add level', '添加档位')}
                        </Button>
                      </div>
                      <div className="space-y-2">
                        {row.scoreLevels.map((lvl, lvlIdx) => (
                          <div key={`${row.id}-lvl-${lvlIdx}`} className="flex items-center gap-2">
                            <Badge variant="outline" className="w-8 justify-center tabular-nums">{lvlIdx}</Badge>
                            <Input
                              aria-label={uiF('Score level {0}', [String(lvlIdx)])}
                              value={lvl}
                              disabled={busy || disabled}
                              placeholder={uiT('Level description', '档位描述')}
                              onChange={event => updateScoreLevel(row.id, lvlIdx, event.target.value)}
                            />
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              disabled={busy || disabled || row.scoreLevels.length <= 1}
                              aria-label={uiF('Remove level {0}', [String(lvlIdx)])}
                              onClick={() => removeScoreLevel(row.id, lvlIdx)}
                            >
                              <IconTrash size={14} aria-hidden="true" />
                            </Button>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}

                  {row.type === 'box' && (
                    <p className="text-xs text-muted-foreground">
                      {uiT(
                        'Box questions locate regions in an image referenced via assets below and automatically send TypeSafe-Danger-Zone-Images: true.',
                        'Box 题型用于定位下方图像资产中的区域，提交时将自动附带请求头 TypeSafe-Danger-Zone-Images: true。',
                      )}
                    </p>
                  )}

                  <details className="text-xs">
                    <summary className="cursor-pointer text-muted-foreground">
                      {uiT('Optional native question extensions (JSON)', '可选单题原生扩展字段（JSON）')}
                    </summary>
                    <div className="mt-2">
                      <Textarea
                        rows={2}
                        className="font-mono text-xs"
                        value={row.extraJson}
                        disabled={busy || disabled}
                        placeholder={uiT('JSON object, e.g. {"custom_field": true}', 'JSON 对象，例如 {"custom_field": true}')}
                        onChange={event => updateQuestion(row.id, { extraJson: event.target.value })}
                      />
                    </div>
                  </details>
                </div>
              );
            })}
          </div>
        </div>

        <details className="space-y-3 rounded-lg border border-border/60 p-3 text-xs">
          <summary className="cursor-pointer font-medium text-foreground">
            {uiT('Native options: image assets, long context & extra JSON fields', '原生扩展选项：图像资产、长上下文与附加 JSON 字段')}
          </summary>
          <div className="mt-3 space-y-4">
            <div className="flex items-start gap-2">
              <Checkbox
                id="systemone-long-context"
                checked={longContext}
                disabled={busy || disabled}
                onCheckedChange={checked => setLongContext(checked === true)}
              />
              <Label htmlFor="systemone-long-context" className="text-xs font-normal leading-snug">
                {uiT(
                  'Enable long context (sends TypeSafe-Danger-Zone-Long-Context: true for 262k context)',
                  '启用长上下文（发送 TypeSafe-Danger-Zone-Long-Context: true，支持 262k 上下文）',
                )}
              </Label>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <Label className="text-xs">{uiT('Image assets (referenced by placeholder in state or instructions)', '图像资产（在 state 或 instructions 中以占位符引用）')}</Label>
                <Button type="button" variant="outline" size="sm" disabled={busy || disabled} onClick={addImageAsset}>
                  <IconPlus size={13} aria-hidden="true" />
                  {uiT('Add image asset', '添加图像资产')}
                </Button>
              </div>
              {assets.map((asset, assetIdx) => (
                <div key={asset.id} className="space-y-2 rounded-md border border-border/60 p-2.5">
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-[10rem_7rem_1fr_auto]">
                    <Input
                      aria-label={uiF('Asset placeholder {0}', [String(assetIdx + 1)])}
                      value={asset.placeholder}
                      disabled={busy || disabled}
                      placeholder={uiT('Placeholder, e.g. photo_1', '占位符名称，例如 photo_1')}
                      onChange={event => updateImageAsset(asset.id, { placeholder: event.target.value })}
                    />
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button type="button" variant="outline" size="sm" disabled={busy || disabled} className="h-9 justify-between font-mono text-xs">
                          <span>
                            {(() => {
                              const found = ASSET_FORMATS.find(item => item.value === asset.format) ?? ASSET_FORMATS[0];
                              return isZh ? found.labelZh : found.labelEn;
                            })()}
                          </span>
                          <IconChevronDown size={14} aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start">
                        <DropdownMenuRadioGroup
                          value={asset.format}
                          onValueChange={val => updateImageAsset(asset.id, { format: val as SystemOneAssetFormat })}
                        >
                          {ASSET_FORMATS.map(fmt => (
                            <DropdownMenuRadioItem key={fmt.value} value={fmt.value}>
                              {isZh ? fmt.labelZh : fmt.labelEn}
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                    <Input
                      type="file"
                      accept="image/png,image/jpeg"
                      disabled={busy || disabled}
                      onChange={event => handleAssetFileChange(asset.id, event)}
                    />
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon"
                      disabled={busy || disabled}
                      aria-label={uiF('Remove asset {0}', [asset.placeholder || String(assetIdx + 1)])}
                      onClick={() => removeImageAsset(asset.id)}
                    >
                      <IconTrash size={14} aria-hidden="true" />
                    </Button>
                  </div>
                  <Textarea
                    rows={2}
                    className="font-mono text-xs"
                    value={asset.dataBase64}
                    disabled={busy || disabled}
                    placeholder={uiT('Or paste raw base64 image bytes…', '或直接粘贴原始 base64 图像字节…')}
                    onChange={event => updateImageAsset(asset.id, { dataBase64: event.target.value })}
                  />
                </div>
              ))}
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="systemone-extra-json" className="text-xs">
                {uiT('Additional top-level native JSON fields (optional)', '附加顶层原生 JSON 字段（选填）')}
              </Label>
              <Textarea
                id="systemone-extra-json"
                rows={2}
                className="font-mono text-xs"
                value={topLevelExtraJson}
                disabled={busy || disabled}
                placeholder={uiT('JSON object, e.g. {"metadata": {"trace": "demo"}}', 'JSON 对象，例如 {"metadata": {"trace": "demo"}}')}
                onChange={event => { setTopLevelExtraJson(event.target.value); setError(''); }}
              />
            </div>
          </div>
        </details>

        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}

        <div className="flex justify-end">
          <Button type="submit" disabled={busy || disabled || !apiKey}>
            {busy ? uiT('Evaluating…', '评估中…') : uiT('Run structured judgment', '执行结构化判断')}
          </Button>
        </div>
      </form>

      {result && (
        <section className="space-y-3 rounded-lg border border-border p-4" aria-live="polite">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex flex-wrap items-center gap-2">
              <Badge variant={result.ok ? 'secondary' : 'destructive'}>
                HTTP {result.httpStatus}
              </Badge>
              {result.model && <span className="font-mono text-muted-foreground">{result.model}</span>}
              <span className="tabular-nums text-muted-foreground">{result.elapsedMs} ms</span>
            </div>
            <div className="flex flex-wrap items-center gap-3 tabular-nums text-muted-foreground">
              <span>
                {uiT('Tokens')}:{' '}
                {result.inputTokens != null
                  ? `${result.inputTokens.toLocaleString(readUILocale())} / ${(result.outputTokens ?? 0).toLocaleString(readUILocale())}`
                  : uiT('Pending verification', '待核验')}
              </span>
              <span>
                {uiT('Customer charge')}:{' '}
                {result.costNanos != null && result.costCurrency
                  ? money(result.costNanos, result.costCurrency)
                  : result.ok && result.inputTokens == null
                    ? uiT('Pending reconciliation', '待对账')
                    : '—'}
              </span>
            </div>
          </div>

          {result.httpStatus === 451 && (
            <Alert variant="destructive">
              <AlertTitle>{uiT('Region restriction (HTTP 451)', '区域限制（HTTP 451）')}</AlertTitle>
              <AlertDescription className="break-words font-mono text-xs">{result.rawBody}</AlertDescription>
            </Alert>
          )}

          {result.answers ? (
            <Table aria-label={uiT('Named answers', '具名答案')}>
              <TableHeader>
                <TableRow>
                  <TableHead>{uiT('Question', '问题')}</TableHead>
                  <TableHead>{uiT('Type', '类型')}</TableHead>
                  <TableHead>{uiT('Answer', '答案')}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {Object.entries(result.answers).map(([qName, qAnswer]) => {
                  const rendered = renderTypedAnswerValue(qAnswer);
                  return (
                    <TableRow key={qName}>
                      <TableCell className="font-mono text-xs">{qName}</TableCell>
                      <TableCell>
                        <Badge variant="outline" className="font-mono text-xs">{rendered.typeBadge}</Badge>
                      </TableCell>
                      <TableCell className="space-y-1 text-xs">
                        <div className="break-words font-mono">{rendered.summary}</div>
                        {rendered.detail && (
                          <div className="break-words font-mono text-[11px] text-muted-foreground">{rendered.detail}</div>
                        )}
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          ) : (
            <pre className="overflow-x-auto rounded bg-muted/50 p-3 font-mono text-xs whitespace-pre-wrap break-words">
              {result.rawBody || uiT('(Empty response body)', '（空响应正文）')}
            </pre>
          )}

          {result.answers && (
            <details className="text-xs">
              <summary className="cursor-pointer text-muted-foreground">
                {uiT('Raw upstream response JSON', '查看原始响应 JSON')}
              </summary>
              <pre className="mt-2 overflow-x-auto rounded bg-muted/50 p-3 font-mono text-xs whitespace-pre-wrap break-words">
                {result.rawBody}
              </pre>
            </details>
          )}
        </section>
      )}
    </section>
  );
}

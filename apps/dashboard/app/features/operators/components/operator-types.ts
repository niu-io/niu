import type { IssuedSession, OperatorSession } from '../api';

export type Credential = IssuedSession & { operatorId: string };
export type ConfirmTarget = { kind: 'operator' | 'session'; id: string } | null;
export type CredentialView = { operatorId: string; token: string; session: OperatorSession };
/** One-time password reset link; the secret exists only in this view and is never persisted. */
export type ResetLinkView = { operatorId: string; url: string; expires_at_unix: number; emailed?: boolean };

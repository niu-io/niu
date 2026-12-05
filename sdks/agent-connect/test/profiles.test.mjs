import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { spawn, spawnSync } from 'node:child_process';
import { lstat, mkdir, mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  assertProfileName,
  defaultProfileName,
  listProfiles,
  removeProfile,
  saveProfileCredential,
  useProfile,
} from '../src/auth/credentials.mjs';

const LOGIN_BIN = fileURLToPath(new URL('../bin/niu-login.mjs', import.meta.url));
const PROFILE_BIN = fileURLToPath(new URL('../bin/niu-profile.mjs', import.meta.url));

const TOKEN_A = 'niu_' + 'a'.repeat(64);
const TOKEN_B = 'niu_' + 'b'.repeat(64);

test('defaultProfileName assigns semantic names without hardcoding private hostnames', () => {
  assert.equal(defaultProfileName('https://niu.io'), 'production');
  assert.equal(defaultProfileName('https://staging.example.com'), 'staging');
  assert.equal(defaultProfileName('http://127.0.0.1:2555'), 'local');
  assert.equal(defaultProfileName('http://localhost:2555'), 'local');
  assert.equal(defaultProfileName('https://api.acme.example/niu'), 'api.acme.example');
  assert.throws(() => assertProfileName('../escape'), /lowercase letters/);
  assert.throws(() => assertProfileName('..'), /lowercase letters/);
  assert.throws(() => assertProfileName('bad name'), /lowercase letters/);
});

test('niu-login saves multiple named profiles without overwriting each other and niu-profile switches cleanly without printing tokens', async () => {
  const makeServer = (token) => new Promise((resolve) => {
    const start = {
      device_secret: 'c'.repeat(64),
      user_code: 'ABCDEF123456',
      verification_uri: '/connect',
      expires_in: 600,
      interval: 5,
    };
    const server = createServer((req, res) => {
      res.setHeader('content-type', 'application/json');
      if (req.method === 'POST' && req.url === '/api/v1/auth/agents') {
        res.statusCode = 201;
        res.end(JSON.stringify(start));
        return;
      }
      if (req.method === 'POST' && req.url === '/api/v1/auth/agents/token') {
        res.statusCode = 200;
        res.end(JSON.stringify({ token, token_type: 'Bearer' }));
        return;
      }
      if (req.method === 'GET' && req.url === '/v1/key') {
        res.statusCode = 200;
        res.end(JSON.stringify({ data: { invocation_allowed: true, invocation_protocols: ['chat'] } }));
        return;
      }
      if (req.method === 'GET' && req.url === '/v1/models') {
        res.statusCode = 200;
        res.end(JSON.stringify({ object: 'list', data: [] }));
        return;
      }
      res.statusCode = 404;
      res.end('{}');
    });
    server.listen(0, '127.0.0.1', () => {
      resolve({ server, origin: `http://127.0.0.1:${server.address().port}` });
    });
  });

  const runCli = (bin, args, env = {}) => new Promise((resolve) => {
    const child = spawn(process.execPath, [bin, ...args], {
      env: { ...process.env, ...env },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.once('close', (code) => resolve({ code, stdout, stderr }));
  });

  const staging = await makeServer(TOKEN_A);
  const prod = await makeServer(TOKEN_B);
  const root = await mkdtemp(join(tmpdir(), 'niu-profiles-cli-'));
  const credPath = join(root, 'niu', 'credential.json');

  try {
    const loginStaging = await runCli(LOGIN_BIN, [
      '--origin', staging.origin,
      '--profile', 'staging',
      '--credentials', credPath,
      '--no-open',
    ]);
    assert.equal(loginStaging.code, 0, loginStaging.stderr);
    assert(!loginStaging.stdout.includes(TOKEN_A));
    assert.match(loginStaging.stdout, /Profile "staging"/);

    // Connect production with --no-activate so staging stays active
    const loginProd = await runCli(LOGIN_BIN, [
      '--origin', prod.origin,
      '--profile', 'production',
      '--credentials', credPath,
      '--no-open',
      '--no-activate',
    ]);
    assert.equal(loginProd.code, 0, loginProd.stderr);
    assert(!loginProd.stdout.includes(TOKEN_B));

    // Legacy credential.json still points to active 'staging'
    assert.equal(JSON.parse(await readFile(credPath, 'utf8')).token, TOKEN_A);
    if (process.platform !== 'win32') {
      assert.equal((await lstat(join(root, 'niu', 'profiles', 'staging.json'))).mode & 0o777, 0o600);
      assert.equal((await lstat(join(root, 'niu', 'profiles', 'production.json'))).mode & 0o777, 0o600);
    }

    // niu-profile list --json shows both without leaking tokens
    const listed = spawnSync(process.execPath, [PROFILE_BIN, 'list', '--credentials', credPath, '--json'], {
      encoding: 'utf8',
    });
    assert.equal(listed.status, 0, listed.stderr);
    assert(!listed.stdout.includes(TOKEN_A));
    assert(!listed.stdout.includes(TOKEN_B));
    const parsed = JSON.parse(listed.stdout);
    assert.equal(parsed.active_profile, 'staging');
    assert.deepEqual(parsed.profiles.map((p) => p.name), ['production', 'staging']);

    // Switch to production via niu-profile use
    const used = spawnSync(process.execPath, [PROFILE_BIN, 'use', 'production', '--credentials', credPath], {
      encoding: 'utf8',
    });
    assert.equal(used.status, 0, used.stderr);
    assert(!used.stdout.includes(TOKEN_B));
    assert.equal(JSON.parse(await readFile(credPath, 'utf8')).token, TOKEN_B);

    // Remove active production profile falls back cleanly to staging
    const removed = spawnSync(process.execPath, [PROFILE_BIN, 'remove', 'production', '--credentials', credPath, '--json'], {
      encoding: 'utf8',
    });
    assert.equal(removed.status, 0, removed.stderr);
    const removedJson = JSON.parse(removed.stdout);
    assert.equal(removedJson.removed, 'production');
    assert.equal(removedJson.active_profile, 'staging');
    assert.equal(JSON.parse(await readFile(credPath, 'utf8')).token, TOKEN_A);
  } finally {
    await new Promise((r) => staging.server.close(r));
    await new Promise((r) => prod.server.close(r));
    await rm(root, { recursive: true, force: true });
  }
});

test('library profile helpers handle legacy fallback and clean removal', async () => {
  const root = await mkdtemp(join(tmpdir(), 'niu-profiles-lib-'));
  const privateDir = join(root, 'private');
  await mkdir(privateDir, { mode: 0o700 });
  const credPath = join(privateDir, 'credential.json');

  try {
    assert.deepEqual(await listProfiles(credPath), { active_profile: null, profiles: [] });
    await saveProfileCredential(credPath, 'production', { origin: 'https://niu.io', token: TOKEN_A });
    await saveProfileCredential(credPath, 'staging', { origin: 'https://staging.example.com', token: TOKEN_B });
    const switched = await useProfile(credPath, 'production');
    assert.equal(switched.profile, 'production');
    assert.equal(switched.base_url, 'https://niu.io/v1');
    assert(!('token' in switched));

    await removeProfile(credPath, 'staging');
    const last = await removeProfile(credPath, 'production');
    assert.equal(last.active_profile, null);
    assert.deepEqual(await listProfiles(credPath), { active_profile: null, profiles: [] });
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

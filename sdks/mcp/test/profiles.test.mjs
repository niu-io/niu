import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { chmod, mkdir, mkdtemp, readFile, realpath, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const MCP_BIN = fileURLToPath(new URL('../bin/niu-mcp.mjs', import.meta.url));
const PROFILE_BIN = fileURLToPath(new URL('../../agent-connect/bin/niu-profile.mjs', import.meta.url));

const STAGING_TOKEN = 'niu_' + 'a'.repeat(64);
const PROD_TOKEN = 'niu_' + 'b'.repeat(64);

function startMockGateway(expectedToken, label) {
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      if (req.headers.authorization !== `Bearer ${expectedToken}`) {
        res.statusCode = 401;
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify({ error: { message: 'wrong token for gateway' } }));
        return;
      }
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify({ data: { label, invocation_allowed: true } }));
    });
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, origin: `http://127.0.0.1:${addr.port}` });
    });
  });
}

function startMcpProcess(args, env, cwd) {
  const child = spawn(process.execPath, [MCP_BIN, ...args], {
    cwd,
    env: { ...process.env, ...env },
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  let output = '';
  let errors = '';
  const replies = new Map();
  child.stderr.on('data', (bytes) => { errors += bytes; });
  child.stdout.on('data', (bytes) => {
    output += bytes;
    let index;
    while ((index = output.indexOf('\n')) >= 0) {
      const line = output.slice(0, index);
      output = output.slice(index + 1);
      const message = JSON.parse(line);
      replies.set(message.id, message);
    }
  });
  const exited = new Promise((resolve) => child.once('exit', resolve));
  let nextId = 1;
  async function rpc(method, params) {
    const id = nextId++;
    child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    const deadline = Date.now() + 10000;
    while (!replies.has(id) && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert(replies.has(id), `MCP response timeout for ${method}; stderr=${errors}`);
    return replies.get(id);
  }
  async function stop() {
    child.kill();
    await exited;
  }
  return { rpc, stop, getStderr: () => errors };
}

async function seedProfiles(dir, { stagingOrigin, prodOrigin, active = 'staging' }) {
  const profilesDir = join(dir, 'profiles');
  await mkdir(profilesDir, { recursive: true, mode: 0o700 });
  await writeFile(
    join(profilesDir, 'staging.json'),
    JSON.stringify({ version: 1, origin: stagingOrigin, token: STAGING_TOKEN }) + '\n',
    { mode: 0o600 },
  );
  await writeFile(
    join(profilesDir, 'production.json'),
    JSON.stringify({ version: 1, origin: prodOrigin, token: PROD_TOKEN }) + '\n',
    { mode: 0o600 },
  );
  if (active) {
    await writeFile(join(dir, 'active-profile'), `${active}\n`, { mode: 0o600 });
    const cred = active === 'staging'
      ? { version: 1, origin: stagingOrigin, token: STAGING_TOKEN }
      : { version: 1, origin: prodOrigin, token: PROD_TOKEN };
    await writeFile(join(dir, 'credential.json'), JSON.stringify(cred) + '\n', { mode: 0o600 });
  }
  return join(dir, 'credential.json');
}

test('one running MCP server switches live between staging and production profiles via MCP and CLI without restarting or leaking tokens', async () => {
  const staging = await startMockGateway(STAGING_TOKEN, 'Staging Key');
  const prod = await startMockGateway(PROD_TOKEN, 'Production Key');
  const root = await mkdtemp(join(tmpdir(), 'niu-mcp-profiles-'));
  const privateDir = join(root, 'niu');
  await mkdir(privateDir, { mode: 0o700 });
  const credFile = await seedProfiles(privateDir, {
    stagingOrigin: staging.origin,
    prodOrigin: prod.origin,
    active: 'staging',
  });
  const mcp = startMcpProcess([], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, root);

  try {
    const listedResp = await mcp.rpc('tools/call', { name: 'list_profiles', arguments: {} });
    assert(!listedResp.result.isError);
    const listedRaw = listedResp.result.content[0].text;
    assert(!listedRaw.includes(STAGING_TOKEN), 'list_profiles must never leak staging token');
    assert(!listedRaw.includes(PROD_TOKEN), 'list_profiles must never leak production token');
    const listed = JSON.parse(listedRaw);
    assert.equal(listed.mode, 'profiles');
    assert.equal(listed.switching_allowed, true);
    assert.equal(listed.active_profile, 'staging');
    assert.deepEqual(listed.profiles.map((p) => p.name), ['production', 'staging']);

    const resourceResp = await mcp.rpc('resources/read', { uri: 'niu://profiles' });
    const resourceRaw = resourceResp.result.contents[0].text;
    assert(!resourceRaw.includes(STAGING_TOKEN));
    assert(!resourceRaw.includes(PROD_TOKEN));
    assert.equal(JSON.parse(resourceRaw).active_profile, 'staging');

    // First inspect_key targets staging
    const stagingKey = await mcp.rpc('tools/call', { name: 'inspect_key', arguments: {} });
    assert(!stagingKey.result.isError);
    assert.equal(JSON.parse(stagingKey.result.content[0].text).data.label, 'Staging Key');

    // Switch live to production inside MCP without restarting
    const switchedResp = await mcp.rpc('tools/call', {
      name: 'switch_profile',
      arguments: { profile: 'production' },
    });
    assert(!switchedResp.result.isError);
    const switchedRaw = switchedResp.result.content[0].text;
    assert(!switchedRaw.includes(PROD_TOKEN), 'switch_profile must never leak token');
    const switched = JSON.parse(switchedRaw);
    assert.equal(switched.switched, true);
    assert.equal(switched.profile, 'production');
    assert.equal(switched.persisted, true);

    // Next inspect_key in the SAME process targets production
    const prodKey = await mcp.rpc('tools/call', { name: 'inspect_key', arguments: {} });
    assert(!prodKey.result.isError);
    assert.equal(JSON.parse(prodKey.result.content[0].text).data.label, 'Production Key');

    // Legacy credential.json was also synced to production
    const syncedLegacy = JSON.parse(await readFile(credFile, 'utf8'));
    assert.equal(syncedLegacy.origin, prod.origin);
    assert.equal(syncedLegacy.token, PROD_TOKEN);

    // Switching externally via niu-profile CLI immediately updates the SAME running MCP process
    const cli = spawnSync(process.execPath, [PROFILE_BIN, 'use', 'staging', '--credentials', credFile], {
      encoding: 'utf8',
    });
    assert.equal(cli.status, 0, cli.stderr);
    assert(!cli.stdout.includes(STAGING_TOKEN));

    const backToStaging = await mcp.rpc('tools/call', { name: 'inspect_key', arguments: {} });
    assert(!backToStaging.result.isError);
    assert.equal(JSON.parse(backToStaging.result.content[0].text).data.label, 'Staging Key');
  } finally {
    await mcp.stop();
    await new Promise((r) => staging.server.close(r));
    await new Promise((r) => prod.server.close(r));
    await rm(root, { recursive: true, force: true });
  }
});

test('NIU_PROFILE isolates a session and in-session switch_profile does not mutate global active-profile', async () => {
  const staging = await startMockGateway(STAGING_TOKEN, 'Staging Isolated');
  const prod = await startMockGateway(PROD_TOKEN, 'Prod Global');
  const root = await mkdtemp(join(tmpdir(), 'niu-mcp-env-profile-'));
  const privateDir = join(root, 'niu');
  await mkdir(privateDir, { mode: 0o700 });
  const credFile = await seedProfiles(privateDir, {
    stagingOrigin: staging.origin,
    prodOrigin: prod.origin,
    active: 'production',
  });
  const mcp = startMcpProcess([], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: 'staging',
    NIU_CREDENTIAL_FILE: credFile,
  }, root);

  try {
    const first = await mcp.rpc('tools/call', { name: 'inspect_key', arguments: {} });
    assert.equal(JSON.parse(first.result.content[0].text).data.label, 'Staging Isolated');

    const switched = await mcp.rpc('tools/call', {
      name: 'switch_profile',
      arguments: { profile: 'production' },
    });
    const parsed = JSON.parse(switched.result.content[0].text);
    assert.equal(parsed.switched, true);
    assert.equal(parsed.persisted, false);

    const second = await mcp.rpc('tools/call', { name: 'inspect_key', arguments: {} });
    assert.equal(JSON.parse(second.result.content[0].text).data.label, 'Prod Global');

    // Global active-profile stayed 'production' untouched (verify by checking content)
    assert.equal((await readFile(join(privateDir, 'active-profile'), 'utf8')).trim(), 'production');
  } finally {
    await mcp.stop();
    await new Promise((r) => staging.server.close(r));
    await new Promise((r) => prod.server.close(r));
    await rm(root, { recursive: true, force: true });
  }
});

test('strict boundaries refuse switching across --hosted, static NIU_API_KEY, mismatched NIU_BASE_URL, traversal, and insecure files', async () => {
  const staging = await startMockGateway(STAGING_TOKEN, 'Staging');
  const prod = await startMockGateway(PROD_TOKEN, 'Prod');
  const root = await mkdtemp(join(tmpdir(), 'niu-mcp-boundaries-'));
  const privateDir = join(root, 'niu');
  await mkdir(privateDir, { mode: 0o700 });
  const credFile = await seedProfiles(privateDir, {
    stagingOrigin: staging.origin,
    prodOrigin: prod.origin,
    active: 'staging',
  });

  // 1. --hosted refuses non-niu.io staging profile
  const hostedMcp = startMcpProcess(['--hosted'], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, root);
  try {
    const listed = JSON.parse((await hostedMcp.rpc('tools/call', { name: 'list_profiles', arguments: {} })).result.content[0].text);
    assert.equal(listed.mode, 'hosted_pinned');
    assert.equal(listed.switching_allowed, false);
    const badSwitch = await hostedMcp.rpc('tools/call', {
      name: 'switch_profile',
      arguments: { profile: 'staging' },
    });
    assert.equal(badSwitch.result.isError, true);
    assert.match(badSwitch.result.content[0].text, /--hosted/);
  } finally {
    await hostedMcp.stop();
  }

  // 2. Static NIU_API_KEY refuses profile switching
  const staticMcp = startMcpProcess([], {
    NIU_API_KEY: PROD_TOKEN,
    NIU_BASE_URL: `${prod.origin}/v1`,
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, root);
  try {
    const listed = JSON.parse((await staticMcp.rpc('tools/call', { name: 'list_profiles', arguments: {} })).result.content[0].text);
    assert.equal(listed.mode, 'static_api_key');
    assert.equal(listed.switching_allowed, false);
    const badSwitch = await staticMcp.rpc('tools/call', {
      name: 'switch_profile',
      arguments: { profile: 'staging' },
    });
    assert.equal(badSwitch.result.isError, true);
    assert.match(badSwitch.result.content[0].text, /NIU_API_KEY/);
  } finally {
    await staticMcp.stop();
  }

  // 3. Traversal, non-private file, and symlink are rejected cleanly
  if (process.platform !== 'win32') {
    await writeFile(
      join(privateDir, 'profiles', 'loose.json'),
      JSON.stringify({ version: 1, origin: staging.origin, token: STAGING_TOKEN }) + '\n',
      { mode: 0o644 },
    );
    await chmod(join(privateDir, 'profiles', 'loose.json'), 0o644);
    await symlink(join(privateDir, 'profiles', 'staging.json'), join(privateDir, 'profiles', 'linked.json'));
  }
  const openMcp = startMcpProcess([], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, root);
  try {
    const traversal = await openMcp.rpc('tools/call', {
      name: 'switch_profile',
      arguments: { profile: '../evil' },
    });
    assert.equal(traversal.result.isError, true);
    assert.match(traversal.result.content[0].text, /lowercase letters/);

    if (process.platform !== 'win32') {
      const loose = await openMcp.rpc('tools/call', {
        name: 'switch_profile',
        arguments: { profile: 'loose' },
      });
      assert.equal(loose.result.isError, true);

      const linked = await openMcp.rpc('tools/call', {
        name: 'switch_profile',
        arguments: { profile: 'linked' },
      });
      assert.equal(linked.result.isError, true);
    }
  } finally {
    await openMcp.stop();
    await new Promise((r) => staging.server.close(r));
    await new Promise((r) => prod.server.close(r));
    await rm(root, { recursive: true, force: true });
  }
});

test('project-local .niu-profile isolates MCP directory from global active profile without leaking across repos', async () => {
  const staging = await startMockGateway(STAGING_TOKEN, 'Repo A Staging Key');
  const prod = await startMockGateway(PROD_TOKEN, 'Global Prod Key');
  const root = await mkdtemp(join(tmpdir(), 'niu-mcp-project-local-'));
  const privateDir = join(root, 'niu');
  const repoA = join(root, 'repo-a');
  const repoANested = join(repoA, 'apps', 'api');
  const repoB = join(root, 'repo-b');
  await mkdir(privateDir, { mode: 0o700 });
  await mkdir(repoANested, { recursive: true });
  await mkdir(repoB, { recursive: true });
  const credFile = await seedProfiles(privateDir, {
    stagingOrigin: staging.origin,
    prodOrigin: prod.origin,
    active: 'production',
  });
  await writeFile(join(repoA, '.niu-profile'), 'staging\n', 'utf8');

  const mcpA = startMcpProcess([], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, repoANested);
  const mcpB = startMcpProcess([], {
    NIU_API_KEY: '',
    NIU_BASE_URL: '',
    NIU_PROFILE: '',
    NIU_CREDENTIAL_FILE: credFile,
  }, repoB);

  try {
    // Repo A nested subdir resolves project-local 'staging'
    const listedA = JSON.parse((await mcpA.rpc('tools/call', { name: 'list_profiles', arguments: {} })).result.content[0].text);
    assert.equal(listedA.active_profile, 'staging');
    assert.equal(listedA.active_source, 'project_local');
    assert.equal(listedA.project_profile_file, join(await realpath(repoA), '.niu-profile'));

    const keyA = JSON.parse((await mcpA.rpc('tools/call', { name: 'inspect_key', arguments: {} })).result.content[0].text);
    assert.equal(keyA.data.label, 'Repo A Staging Key');
    assert.equal(keyA.summary.active_profile, 'staging');
    assert.equal(keyA.summary.profile_source, 'project_local');

    // Repo B (no .niu-profile) uses global active 'production'
    const keyB = JSON.parse((await mcpB.rpc('tools/call', { name: 'inspect_key', arguments: {} })).result.content[0].text);
    assert.equal(keyB.data.label, 'Global Prod Key');
    assert.equal(keyB.summary.active_profile, 'production');
    assert.equal(keyB.summary.profile_source, 'global_active');

    // Switching in-session in Repo A does not mutate global active-profile
    const sw = JSON.parse((await mcpA.rpc('tools/call', { name: 'switch_profile', arguments: { profile: 'production' } })).result.content[0].text);
    assert.equal(sw.switched, true);
    assert.equal(sw.persisted, false);
    assert.equal((await readFile(join(privateDir, 'active-profile'), 'utf8')).trim(), 'production');

    // connect_guide in authenticated session reports workspace/key label and profile source
    const guideA = JSON.parse((await mcpA.rpc('tools/call', { name: 'connect_guide', arguments: {} })).result.content[0].text);
    assert.equal(guideA.authenticated, true);
    assert.equal(guideA.key_label, 'Global Prod Key');
    assert.equal(guideA.active_source, 'session');
  } finally {
    await mcpA.stop();
    await mcpB.stop();
    await new Promise((r) => staging.server.close(r));
    await new Promise((r) => prod.server.close(r));
    await rm(root, { recursive: true, force: true });
  }
});

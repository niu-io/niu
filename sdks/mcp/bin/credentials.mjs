import {constants,lstat,mkdir,open,readdir,rename,rm} from 'node:fs/promises';
import {randomUUID} from 'node:crypto';
import {homedir} from 'node:os';
import {dirname,join} from 'node:path';

const PROFILE_NAME_PATTERN=/^[a-z0-9][a-z0-9._-]{0,39}$/;

function assertProfileName(raw) {
  const name=typeof raw==='string'?raw.trim().toLowerCase():'';
  if (!name || name==='.' || name==='..' || !PROFILE_NAME_PATTERN.test(name)) {
    throw new Error('Profile name must be 1-40 lowercase letters, digits, dots, underscores, or hyphens');
  }
  return name;
}

function assertPrivateStat(info,kind) {
  const okType=kind==='directory'?info.isDirectory():info.isFile();
  if (!okType || info.isSymbolicLink() || (process.platform!=='win32' && ((info.mode&0o077)!==0 || info.uid!==process.getuid()))) {
    throw new Error(`private ${kind} required`);
  }
}

function defaultCredentialPath(env) {
  return env.NIU_CREDENTIAL_FILE?.trim() || join(homedir(),'.config','niu','credential.json');
}

function storePaths(env) {
  const legacyPath=defaultCredentialPath(env);
  const baseDir=dirname(legacyPath);
  const profilesDir=join(baseDir,'profiles');
  const activePath=join(baseDir,'active-profile');
  return {
    baseDir,
    legacyPath,
    profilesDir,
    activePath,
    profilePath(name) {
      return join(profilesDir,`${assertProfileName(name)}.json`);
    },
  };
}

async function readPrivateCredential(path) {
  let file;
  try {
    file=await open(path,constants.O_RDONLY | (constants.O_NOFOLLOW || 0));
    const stat=await file.stat();
    if (!stat.isFile() || stat.size>16384 || (process.platform!=='win32' && ((stat.mode&0o077)!==0 || stat.uid!==process.getuid()))) {
      throw new Error('private file required');
    }
    const saved=JSON.parse(await file.readFile('utf8'));
    const origin=new URL(saved.origin);
    if (
      saved.version!==1 ||
      !/^niu_[0-9a-f]{64}$/.test(saved.token) ||
      origin.origin!==saved.origin ||
      (origin.protocol!=='https:' && !(origin.protocol==='http:' && ['localhost','127.0.0.1','[::1]'].includes(origin.hostname)))
    ) {
      throw new Error('invalid credential');
    }
    const mount=saved.base_path ?? '';
    if (typeof mount!=='string' || (mount!=='' && !/^\/[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*$/.test(mount))) {
      throw new Error('invalid deployment path');
    }
    return {
      origin:origin.origin,
      base_path:mount,
      base_url:`${origin.origin}${mount}/v1`,
      token:saved.token,
    };
  } finally {
    await file?.close();
  }
}

async function readActiveProfileName(activePath) {
  let file;
  try {
    file=await open(activePath,constants.O_RDONLY | (constants.O_NOFOLLOW || 0));
    const stat=await file.stat();
    if (!stat.isFile() || stat.size>256 || (process.platform!=='win32' && ((stat.mode&0o077)!==0 || stat.uid!==process.getuid()))) {
      throw new Error('private active-profile file required');
    }
    const raw=(await file.readFile('utf8')).trim();
    if (!raw) return null;
    return assertProfileName(raw);
  } catch(error) {
    if (error && error.code==='ENOENT') return null;
    throw error;
  } finally {
    await file?.close();
  }
}

async function writePrivateAtomic(destination,content) {
  const directory=dirname(destination);
  await mkdir(directory,{recursive:true,mode:0o700});
  const dirInfo=await lstat(directory);
  assertPrivateStat(dirInfo,'directory');
  try {
    const targetInfo=await lstat(destination);
    assertPrivateStat(targetInfo,'file');
  } catch(error) {
    if (!error || error.code!=='ENOENT') throw error;
  }
  const temporary=join(directory,`.niu-mcp-tmp-${randomUUID()}`);
  let file;
  try {
    file=await open(temporary,'wx',0o600);
    await file.writeFile(content,'utf8');
    await file.sync();
    await file.close();
    file=undefined;
    await rename(temporary,destination);
  } finally {
    await file?.close();
    await rm(temporary,{force:true});
  }
}

function profileSortRank(name) {
  if (name==='production') return 0;
  if (name==='staging') return 1;
  if (name==='local') return 2;
  return 3;
}

function compareProfiles(a,b) {
  const diff=profileSortRank(a.name)-profileSortRank(b.name);
  return diff!==0?diff:a.name.localeCompare(b.name);
}

function normalizeConfiguredBase(raw) {
  const trimmed=raw?.trim() ?? '';
  if (!trimmed) return '';
  return trimmed.replace(/\/+$/,'');
}

export function createCredentialRuntime(env,args=[],hostedBaseURL='https://niu.io/v1') {
  const hosted=args.includes('--hosted');
  let sessionProfile=null;

  function envProfileOverride() {
    const raw=env.NIU_PROFILE?.trim() ?? '';
    return raw?assertProfileName(raw):null;
  }

  function safeEnvProfileOverride() {
    const raw=env.NIU_PROFILE?.trim() ?? '';
    if (!raw) return null;
    try {return assertProfileName(raw);} catch {return raw;}
  }

  function pinnedBaseURL() {
    if (hosted) return normalizeConfiguredBase(hostedBaseURL);
    return normalizeConfiguredBase(env.NIU_BASE_URL);
  }

  async function resolveActiveProfileName() {
    if (sessionProfile) return sessionProfile;
    const fromEnv=envProfileOverride();
    if (fromEnv) return fromEnv;
    const paths=storePaths(env);
    try {
      return await readActiveProfileName(paths.activePath);
    } catch {
      return null;
    }
  }

  async function resolveEnvironment() {
    if (env.NIU_API_KEY?.trim()) return env;
    const paths=storePaths(env);
    const activeName=await resolveActiveProfileName();
    try {
      const saved=activeName
        ? await readPrivateCredential(paths.profilePath(activeName))
        : await readPrivateCredential(paths.legacyPath);
      const pinned=pinnedBaseURL();
      if (pinned && pinned!==saved.base_url) {
        throw new Error('origin mismatch');
      }
      return {
        ...env,
        NIU_API_KEY:saved.token,
        NIU_BASE_URL:saved.base_url,
        NIU_LOG_PAYLOADS:env.NIU_LOG_PAYLOADS || 'false',
      };
    } catch {
      throw new Error('Niu login is missing, invalid or does not match this gateway. Run niu-login for this Niu origin (or switch_profile) and retry.');
    }
  }

  async function listProfiles() {
    const staticKey=Boolean(env.NIU_API_KEY?.trim());
    const configuredBase=normalizeConfiguredBase(env.NIU_BASE_URL);
    const pinned=pinnedBaseURL();
    const envProfile=safeEnvProfileOverride();
    const paths=storePaths(env);
    let activeName=null;
    if (!staticKey) {
      try {activeName=await resolveActiveProfileName();} catch {activeName=null;}
    }

    const profiles=[];
    try {
      const dirInfo=await lstat(paths.profilesDir);
      assertPrivateStat(dirInfo,'directory');
      const entries=await readdir(paths.profilesDir);
      for (const entry of entries) {
        if (entry.startsWith('.') || !entry.endsWith('.json')) continue;
        const name=entry.slice(0,-5);
        if (!PROFILE_NAME_PATTERN.test(name)) continue;
        try {
          const saved=await readPrivateCredential(join(paths.profilesDir,entry));
          profiles.push({
            name,
            origin:saved.origin,
            base_path:saved.base_path,
            base_url:saved.base_url,
            active:!staticKey && name===activeName,
          });
        } catch {
          // Skip invalid or non-private entries without breaking discovery.
        }
      }
    } catch(error) {
      if (!error || error.code!=='ENOENT') {
        // Ignore missing/unreadable directory during discovery.
      }
    }
    profiles.sort(compareProfiles);

    if (profiles.length===0 && !staticKey) {
      try {
        const legacy=await readPrivateCredential(paths.legacyPath);
        profiles.push({
          name:'default',
          origin:legacy.origin,
          base_path:legacy.base_path,
          base_url:legacy.base_url,
          active:true,
          legacy:true,
        });
      } catch {
        // No saved legacy credential yet.
      }
    }

    let mode='profiles';
    let switching_allowed=true;
    let switching_blocked_reason=null;
    if (staticKey) {
      mode='static_api_key';
      switching_allowed=false;
      switching_blocked_reason='Static NIU_API_KEY is set in the MCP environment. Remove NIU_API_KEY and connect environments with niu-login to enable live profile switching.';
    } else if (hosted) {
      mode='hosted_pinned';
      switching_allowed=profiles.some(p=>!p.legacy && p.base_url===pinned && !p.active);
      switching_blocked_reason=`--hosted pins this MCP server to ${hostedBaseURL}. Only profiles on ${hostedBaseURL} can be used here; remove --hosted from your MCP configuration to switch between staging and production.`;
    } else if (configuredBase) {
      mode='base_url_pinned';
      switching_allowed=profiles.some(p=>!p.legacy && p.base_url===pinned && !p.active);
      switching_blocked_reason=`NIU_BASE_URL pins this MCP server to ${configuredBase}. Remove NIU_BASE_URL from your MCP configuration to switch across environments.`;
    }

    const activeEntry=profiles.find(p=>p.active) ?? null;
    const effectiveBase=staticKey
      ? (configuredBase || (hosted?normalizeConfiguredBase(hostedBaseURL):null))
      : activeEntry?.base_url ?? null;
    const effectiveOrigin=staticKey
      ? (effectiveBase?effectiveBase.replace(/\/v1$/,''):null)
      : activeEntry?.origin ?? null;

    return {
      mode,
      switching_allowed,
      switching_blocked_reason,
      active_profile:activeEntry?.name ?? null,
      active_origin:effectiveOrigin,
      active_base_url:effectiveBase,
      env_profile_override:envProfile,
      profiles,
    };
  }

  async function switchProfile(rawName) {
    const name=assertProfileName(rawName);
    if (env.NIU_API_KEY?.trim()) {
      throw new Error('Cannot switch profiles while static NIU_API_KEY is set in the MCP environment. Remove NIU_API_KEY and use niu-login profiles instead.');
    }
    const paths=storePaths(env);
    let saved;
    try {
      saved=await readPrivateCredential(paths.profilePath(name));
    } catch(error) {
      if (error && error.code==='ENOENT') {
        throw new Error(`Profile "${name}" was not found. Connect it once with: niu-login --profile ${name} --origin <gateway-url>`);
      }
      throw new Error(`Profile "${name}" could not be loaded: ${error instanceof Error?error.message:'invalid profile credential'}`);
    }
    const pinned=pinnedBaseURL();
    if (pinned && pinned!==saved.base_url) {
      if (hosted) {
        throw new Error(`Cannot switch to profile "${name}" (${saved.origin}) while niu-mcp is started with --hosted (pinned to ${hostedBaseURL}). Remove --hosted from your MCP config to switch environments.`);
      }
      throw new Error(`Cannot switch to profile "${name}" (${saved.origin}) while NIU_BASE_URL pins ${pinned}. Remove NIU_BASE_URL from your MCP config to switch environments.`);
    }

    const envProfile=envProfileOverride();
    let persisted=false;
    if (envProfile) {
      // Respect project-local NIU_PROFILE isolation: switch only in this MCP session.
      sessionProfile=name;
    } else {
      await writePrivateAtomic(paths.activePath,`${name}\n`);
      await writePrivateAtomic(
        paths.legacyPath,
        JSON.stringify({version:1,origin:saved.origin,...(saved.base_path?{base_path:saved.base_path}:{}),token:saved.token})+'\n',
      );
      sessionProfile=null;
      persisted=true;
    }

    return {
      switched:true,
      profile:name,
      origin:saved.origin,
      base_path:saved.base_path,
      base_url:saved.base_url,
      persisted,
      note:persisted
        ? 'Active Niu environment switched and persisted. Call inspect_key and list_models to refresh workspace permissions and available models.'
        : 'Active Niu environment switched for this MCP session (NIU_PROFILE env override active). Call inspect_key and list_models to refresh workspace permissions and available models.',
    };
  }

  return {
    resolveEnvironment,
    profileManager:{listProfiles,switchProfile},
  };
}

export async function credentialEnvironment(env,args=[],hostedBaseURL='https://niu.io/v1') {
  return createCredentialRuntime(env,args,hostedBaseURL).resolveEnvironment();
}

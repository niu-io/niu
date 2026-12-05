import {deploymentURL,validBasePath} from './deployment.mjs';
import {constants,mkdir,open,readdir,readFile,rename,rm,lstat} from 'node:fs/promises';
import {dirname,join,resolve} from 'node:path';
import {randomUUID} from 'node:crypto';

export const PROFILE_NAME_PATTERN=/^[a-z0-9][a-z0-9._-]{0,39}$/;

export function assertProfileName(raw) {
  const name=typeof raw==='string'?raw.trim().toLowerCase():'';
  if (!name || name==='.' || name==='..' || !PROFILE_NAME_PATTERN.test(name)) {
    throw new Error('Profile name must be 1-40 lowercase letters, digits, dots, underscores, or hyphens');
  }
  return name;
}

export function defaultProfileName(origin) {
  const parsed=deploymentURL(origin);
  const host=new URL(parsed.origin).hostname.toLowerCase();
  if (host==='niu.io') return 'production';
  if (host.startsWith('staging.')) return 'staging';
  if (host==='localhost' || host==='127.0.0.1' || host==='::1' || host==='[::1]') return 'local';
  const cleaned=host.replace(/[^a-z0-9._-]/g,'-').replace(/^[^a-z0-9]+/,'').slice(0,40);
  return PROFILE_NAME_PATTERN.test(cleaned)?cleaned:'default';
}

export function profileStorePaths(credentialFile) {
  const baseDir=dirname(credentialFile);
  const profilesDir=join(baseDir,'profiles');
  const activePath=join(baseDir,'active-profile');
  return {
    baseDir,
    legacyPath:credentialFile,
    profilesDir,
    activePath,
    profilePath(name) {
      return join(profilesDir,`${assertProfileName(name)}.json`);
    },
  };
}

function assertPrivateStat(info,kind) {
  const okType=kind==='directory'?info.isDirectory():info.isFile();
  if (!okType || info.isSymbolicLink() || (process.platform!=='win32' && ((info.mode&0o077)!==0 || info.uid!==process.getuid()))) {
    throw new Error(`Niu credential ${kind} must be private and owned by the current user`);
  }
}

/** Atomic owner-only persistence. Destination is supplied by the host adapter,
 * never by a remote authorization response. No credential is printed. */
export async function prepareCredentialStorage(destination) {
  const directory=dirname(destination);
  await mkdir(directory,{recursive:true,mode:0o700});
  const info=await lstat(directory);
  assertPrivateStat(info,'directory');
  try {
    const target=await lstat(destination);
    assertPrivateStat(target,'file');
  } catch(error) {if(error.code!=='ENOENT')throw error;}
  const probe=join(directory,`.credential-check-${randomUUID()}`);
  const file=await open(probe,'wx',0o600);
  try {await file.sync();} finally {await file.close();await rm(probe,{force:true});}
}

async function writePrivateText(destination,text) {
  await prepareCredentialStorage(destination);
  const directory=dirname(destination);
  const temporary=join(directory,`.niu-tmp-${randomUUID()}`);
  let file;
  try {
    file=await open(temporary,'wx',0o600);
    await file.writeFile(text,'utf8');
    await file.sync();await file.close();file=undefined;
    await rename(temporary,destination);
  } finally {await file?.close();await rm(temporary,{force:true});}
}

export async function saveCredential(destination,credential) {
  if (!/^niu_[0-9a-f]{64}$/.test(credential.token) || !validBasePath(credential.base_path ?? '') || deploymentURL(credential.origin).origin!==credential.origin) throw new Error('Invalid Niu credential');
  await writePrivateText(destination,JSON.stringify({version:1,origin:credential.origin,...(credential.base_path ? {base_path:credential.base_path} : {}),token:credential.token})+'\n');
}

export async function readCredential(destination) {
  let file;
  try {
    file=await open(destination,constants.O_RDONLY | (constants.O_NOFOLLOW || 0));
    const info=await file.stat();
    if (!info.isFile() || info.size>16384 || (process.platform!=='win32' && ((info.mode&0o077)!==0 || info.uid!==process.getuid()))) {
      throw new Error('Niu credential file must be private and owned by the current user');
    }
    const result=JSON.parse(await file.readFile('utf8'));
    if (result.version!==1 || !/^niu_[0-9a-f]{64}$/.test(result.token) || !validBasePath(result.base_path ?? '') || deploymentURL(result.origin).origin!==result.origin) throw new Error('Invalid saved Niu credential');
    return {origin:result.origin,base_path:result.base_path ?? '',token:result.token};
  } catch(error) {
    if (error && (error.code==='ELOOP' || error.code==='EMLINK')) {
      throw new Error('Niu credential file must be private and owned by the current user');
    }
    throw error;
  } finally {
    await file?.close();
  }
}

export async function readActiveProfileName(credentialFile) {
  const {activePath}=profileStorePaths(credentialFile);
  let file;
  try {
    file=await open(activePath,constants.O_RDONLY | (constants.O_NOFOLLOW || 0));
    const info=await file.stat();
    if (!info.isFile() || info.size>256 || (process.platform!=='win32' && ((info.mode&0o077)!==0 || info.uid!==process.getuid()))) {
      throw new Error('Niu active-profile file must be private and owned by the current user');
    }
    const raw=(await file.readFile('utf8')).trim();
    if (!raw) return null;
    return assertProfileName(raw);
  } catch(error) {
    if (error && error.code==='ENOENT') return null;
    if (error && (error.code==='ELOOP' || error.code==='EMLINK')) {
      throw new Error('Niu active-profile file must be private and owned by the current user');
    }
    throw error;
  } finally {
    await file?.close();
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

/** Save a named connection profile without printing tokens. When activate=true,
 * updates the active-profile pointer and keeps legacy credential.json synced. */
export async function saveProfileCredential(credentialFile,profileName,credential,{activate=true}={}) {
  const name=assertProfileName(profileName);
  const paths=profileStorePaths(credentialFile);
  await prepareCredentialStorage(paths.legacyPath);
  const target=paths.profilePath(name);
  await saveCredential(target,credential);
  if (activate) {
    await writePrivateText(paths.activePath,`${name}\n`);
    await saveCredential(paths.legacyPath,credential);
  }
  const base_path=credential.base_path ?? '';
  return {
    profile:name,
    origin:credential.origin,
    base_path,
    base_url:`${credential.origin}${base_path}/v1`,
    active:Boolean(activate),
  };
}

/** List saved profiles and active selection. Never returns tokens. */
export async function listProfiles(credentialFile) {
  const paths=profileStorePaths(credentialFile);
  let activeName=null;
  try {activeName=await readActiveProfileName(credentialFile);} catch {activeName=null;}
  const profiles=[];
  try {
    const dirInfo=await lstat(paths.profilesDir);
    assertPrivateStat(dirInfo,'directory');
    const entries=await readdir(paths.profilesDir);
    for (const entry of entries) {
      if (entry.startsWith('.') || !entry.endsWith('.json')) continue;
      const rawName=entry.slice(0,-5);
      if (!PROFILE_NAME_PATTERN.test(rawName)) continue;
      try {
        const cred=await readCredential(join(paths.profilesDir,entry));
        profiles.push({
          name:rawName,
          origin:cred.origin,
          base_path:cred.base_path,
          base_url:`${cred.origin}${cred.base_path}/v1`,
          active:rawName===activeName,
        });
      } catch {
        // Ignore unreadable or non-conforming entries rather than crashing discovery.
      }
    }
  } catch(error) {
    if (!error || error.code!=='ENOENT') throw error;
  }
  profiles.sort(compareProfiles);
  if (profiles.length===0) {
    try {
      const legacy=await readCredential(paths.legacyPath);
      return {
        active_profile:'default',
        profiles:[{
          name:'default',
          origin:legacy.origin,
          base_path:legacy.base_path,
          base_url:`${legacy.origin}${legacy.base_path}/v1`,
          active:true,
          legacy:true,
        }],
      };
    } catch {
      return {active_profile:null,profiles:[]};
    }
  }
  const activeExists=activeName!==null && profiles.some(p=>p.name===activeName);
  return {active_profile:activeExists?activeName:null,profiles};
}

/** Switch active profile and keep legacy credential.json synced. Never returns tokens. */
export async function useProfile(credentialFile,profileName) {
  const name=assertProfileName(profileName);
  const paths=profileStorePaths(credentialFile);
  const target=paths.profilePath(name);
  let cred;
  try {
    cred=await readCredential(target);
  } catch(error) {
    if (error && error.code==='ENOENT') {
      throw new Error(`Profile "${name}" not found. Connect it once with: niu-login --profile ${name} --origin <gateway-url>`);
    }
    throw error;
  }
  await writePrivateText(paths.activePath,`${name}\n`);
  await saveCredential(paths.legacyPath,cred);
  return {
    profile:name,
    origin:cred.origin,
    base_path:cred.base_path,
    base_url:`${cred.origin}${cred.base_path}/v1`,
  };
}

/** Remove a saved profile. If it was active, activates the next available profile or clears active state. */
export async function removeProfile(credentialFile,profileName) {
  const name=assertProfileName(profileName);
  const paths=profileStorePaths(credentialFile);
  const target=paths.profilePath(name);
  let stat;
  try {
    stat=await lstat(target);
  } catch(error) {
    if (error && error.code==='ENOENT') throw new Error(`Profile "${name}" not found.`);
    throw error;
  }
  assertPrivateStat(stat,'file');
  await rm(target);
  let activeName=null;
  try {activeName=await readActiveProfileName(credentialFile);} catch {activeName=null;}
  if (activeName!==name) {
    return {removed:name,active_profile:activeName};
  }
  const remaining=await listProfiles(credentialFile);
  const nextNamed=remaining.profiles.find(p=>!p.legacy);
  if (nextNamed) {
    await useProfile(credentialFile,nextNamed.name);
    return {removed:name,active_profile:nextNamed.name};
  }
  await rm(paths.activePath,{force:true});
  await rm(paths.legacyPath,{force:true});
  return {removed:name,active_profile:null};
}

/**
 * Search upward from startDir for a project-local profile marker (.niu-profile or .niu/profile).
 * Marker files contain only a profile name (never secrets); symlinks are refused.
 */
export async function findProjectProfile(startDir=process.cwd()) {
  let current=resolve(startDir);
  while (true) {
    const candidates=[join(current,'.niu-profile'),join(current,'.niu','profile')];
    for (const candidate of candidates) {
      let file;
      try {
        file=await open(candidate,constants.O_RDONLY | (constants.O_NOFOLLOW || 0));
        const stat=await file.stat();
        if (!stat.isFile()) continue;
        if (stat.size>256) {
          throw new Error(`Project profile file ${candidate} exceeds 256 bytes`);
        }
        const raw=(await file.readFile('utf8')).trim();
        if (!raw) continue;
        try {
          return {name:assertProfileName(raw),path:candidate};
        } catch(err) {
          throw new Error(`Invalid profile name in ${candidate}: ${err instanceof Error?err.message:'invalid name'}`);
        }
      } catch(error) {
        if (error && (error.code==='ENOENT' || error.code==='ENOTDIR' || error.code==='EISDIR' || error.code==='EACCES')) {
          continue;
        }
        if (error && (error.code==='ELOOP' || error.code==='EMLINK')) {
          throw new Error(`Project profile file ${candidate} must not be a symlink`);
        }
        throw error;
      } finally {
        await file?.close();
      }
    }
    const parent=dirname(current);
    if (parent===current) return null;
    current=parent;
  }
}

/**
 * Atomically write a non-secret profile name to <directory>/.niu-profile (refuses symlinks).
 */
export async function writeProjectProfile(directory,profileName) {
  const name=assertProfileName(profileName);
  const targetDir=resolve(directory);
  const destination=join(targetDir,'.niu-profile');
  try {
    const existing=await lstat(destination);
    if (!existing.isFile() || existing.isSymbolicLink()) {
      throw new Error(`Refusing to overwrite non-regular file or symlink at ${destination}`);
    }
  } catch(error) {
    if (!error || error.code!=='ENOENT') throw error;
  }
  const temporary=join(targetDir,`.niu-profile-tmp-${randomUUID()}`);
  let file;
  try {
    file=await open(temporary,'wx',0o644);
    await file.writeFile(`${name}\n`,'utf8');
    await file.sync();
    await file.close();
    file=undefined;
    await rename(temporary,destination);
  } finally {
    await file?.close();
    await rm(temporary,{force:true});
  }
  return destination;
}

/**
 * Pin an existing named profile for the current directory in .niu-profile without
 * mutating the global active-profile pointer or legacy credential.json.
 */
export async function useProjectProfile(credentialFile,profileName,directory=process.cwd()) {
  const name=assertProfileName(profileName);
  const paths=profileStorePaths(credentialFile);
  const target=paths.profilePath(name);
  let cred;
  try {
    cred=await readCredential(target);
  } catch(error) {
    if (error && error.code==='ENOENT') {
      throw new Error(`Profile "${name}" not found. Connect it once with: npx @niu-io/agent-connect login --local --profile ${name} --origin <gateway-url>`);
    }
    throw error;
  }
  const projectProfileFile=await writeProjectProfile(directory,name);
  return {
    profile:name,
    origin:cred.origin,
    base_path:cred.base_path,
    base_url:`${cred.origin}${cred.base_path}/v1`,
    scope:'project_local',
    project_profile_file:projectProfileFile,
  };
}

/**
 * Resolve effective profile across NIU_PROFILE -> project-local (.niu-profile / .niu/profile)
 * -> global active-profile -> legacy credential.json. Never returns tokens.
 */
export async function resolveEffectiveProfile(credentialFile,{cwd=process.cwd(),env=process.env}={}) {
  const listed=await listProfiles(credentialFile);
  const rawEnv=env?.NIU_PROFILE?.trim() ?? '';
  const envProfile=rawEnv?assertProfileName(rawEnv):null;
  const projectLocal=await findProjectProfile(cwd);

  let activeProfile=listed.active_profile;
  let activeSource=null;
  if (envProfile) {
    activeProfile=envProfile;
    activeSource='env_profile';
  } else if (projectLocal) {
    activeProfile=projectLocal.name;
    activeSource='project_local';
  } else if (listed.active_profile) {
    const isLegacy=listed.profiles.some(p=>p.name===listed.active_profile && p.legacy);
    activeSource=isLegacy?'legacy':'global_active';
  }

  const profiles=listed.profiles.map(p=>({
    ...p,
    active:p.name===activeProfile,
  }));

  return {
    active_profile:activeProfile,
    active_source:activeSource,
    project_profile_file:projectLocal?.path ?? null,
    env_profile_override:envProfile,
    global_active_profile:listed.active_profile,
    profiles,
  };
}

#!/usr/bin/env node
import {homedir} from 'node:os';
import {join} from 'node:path';
import {spawn} from 'node:child_process';
import {authorizeDevice} from '../src/auth/device.mjs';
import {
  assertProfileName,
  defaultProfileName,
  prepareCredentialStorage,
  profileStorePaths,
  removeProfile,
  resolveEffectiveProfile,
  saveProfileCredential,
  useProfile,
  useProjectProfile,
  writeProjectProfile,
} from '../src/auth/credentials.mjs';

const USAGE='Usage: niu-login [--origin URL] [--profile NAME] [--local|--project] [--client NAME] [--workspace SLUG] [--credentials PATH] [--task TEXT] [--capability pools:read] [--no-open] [--no-activate] | niu-login --list | --use NAME [--local|--project] | --remove NAME';

const args=process.argv.slice(2);
const options={
  origin:'https://niu.io',
  client:'Codex',
  credentials:process.env.NIU_CREDENTIAL_FILE?.trim() || join(homedir(),'.config','niu','credential.json'),
  open:true,
  activate:true,
  local:false,
  capabilities:[],
  task:undefined,
  workspace:undefined,
  profile:undefined,
  list:false,
  use:undefined,
  remove:undefined,
};
try {
 for(let i=0;i<args.length;i++) {
  const flag=args[i];
  if(flag==='--capability' && args[i+1]){options.capabilities.push(args[++i]);continue;}
  if(flag==='--no-open'){options.open=false;continue;}
  if(flag==='--no-activate'){options.activate=false;continue;}
  if(flag==='--local' || flag==='--project'){options.local=true;continue;}
  if(flag==='--list'){options.list=true;continue;}
  const key=({
    '--origin':'origin',
    '--client':'client',
    '--credentials':'credentials',
    '--task':'task',
    '--workspace':'workspace',
    '--profile':'profile',
    '--use':'use',
    '--remove':'remove',
  })[flag];
  if(!key || !args[i+1] || args[i+1].startsWith('--')) throw new Error(USAGE);
  options[key]=args[++i];
 }
 const actionCount=[options.list,options.use!==undefined,options.remove!==undefined].filter(Boolean).length;
 if(actionCount>1) throw new Error(USAGE);
 if(options.list){
  const listed=await resolveEffectiveProfile(options.credentials,{cwd:process.cwd(),env:process.env});
  if(listed.profiles.length===0){
   process.stdout.write('No Niu connection profiles saved. Run: npx @niu-io/agent-connect login --origin https://niu.io\n');
  } else {
   for(const item of listed.profiles){
    const sourceTag=item.active && listed.active_source==='project_local'
      ? ` (project-local: ${listed.project_profile_file})`
      : item.active && listed.active_source==='env_profile'
        ? ' (NIU_PROFILE)'
        : item.legacy
          ? ' (legacy credential.json)'
          : '';
    process.stdout.write(`${item.active?'*':' '} ${item.name}  ${item.origin}${item.base_path}${sourceTag}\n`);
   }
  }
  process.exit(0);
 }
 if(options.use!==undefined){
  if(options.local){
   const pinned=await useProjectProfile(options.credentials,options.use,process.cwd());
   process.stdout.write(`Pinned Niu profile "${pinned.profile}" (${pinned.origin}${pinned.base_path}) for this directory in ${pinned.project_profile_file} (global active profile unchanged).\n`);
   process.exit(0);
  }
  const switched=await useProfile(options.credentials,options.use);
  process.stdout.write(`Switched active Niu profile to "${switched.profile}" (${switched.origin}${switched.base_path}). Running MCP sessions will use this environment automatically.\n`);
  process.exit(0);
 }
 if(options.remove!==undefined){
  const removed=await removeProfile(options.credentials,options.remove);
  process.stdout.write(`Removed Niu profile "${removed.removed}".${removed.active_profile?` Active profile is now "${removed.active_profile}".`:' No active profile remains.'}\n`);
  process.exit(0);
 }
 const profileName=options.profile!==undefined?assertProfileName(options.profile):defaultProfileName(options.origin);
 await prepareCredentialStorage(options.credentials);
 await prepareCredentialStorage(profileStorePaths(options.credentials).profilePath(profileName));
 const controller=new AbortController();
 process.once('SIGINT',()=>controller.abort());
 const credential=await authorizeDevice({baseURL:options.origin,clientName:options.client,capabilities:options.capabilities,task:options.task,workspace:options.workspace,signal:controller.signal,showVerification:async({url,code,task})=>{
  process.stdout.write(`Review this Niu connection in your browser:\n${url}\nVerification code: ${code}\n${task?`Requested task: ${task}\n`:''}Waiting for your decision…\n`);
  if(options.open){
   const command=process.platform==='darwin'?'open':process.platform==='win32'?null:'xdg-open';
   if(command){const child=spawn(command,[url],{stdio:'ignore',detached:true});child.on('error',()=>{});child.unref();}
  }
 }});
 const saved=await saveProfileCredential(options.credentials,profileName,credential,{activate:options.local?false:options.activate});
 const projectProfileFile=options.local?await writeProjectProfile(process.cwd(),profileName):null;
 let invocationAllowed;
 let invocationProtocols;
 for(const path of ['/v1/key','/v1/models']){
  const response=await fetch(new URL((credential.base_path || '')+path,credential.origin),{headers:{authorization:`Bearer ${credential.token}`},signal:controller.signal,redirect:'error'});
  if(!response.ok)throw new Error(`Authorization saved, but connection verification failed (HTTP ${response.status}). Recheck Niu access before proceeding.`);
  if(path==='/v1/key'){const key=(await response.json()).data;invocationAllowed=key?.invocation_allowed;invocationProtocols=Array.isArray(key?.invocation_protocols)?key.invocation_protocols:undefined;}
 }
 process.stdout.write(invocationAllowed===false
  ? 'Model invocation is not authorized. Discovery and approved management operations remain available; no paid call is permitted by this connection.\n'
  : invocationAllowed===true
   ? `Model invocation is authorized${invocationProtocols?.length?` for: ${invocationProtocols.join(', ')}`:'; the deployment did not report interface scope'}. Calls use the existing workspace and key spending limits. This connection does not add a separate trial budget or cap owner-funded Provider expense; inspect /v1/key spending_limits before paid trials.\n`
   : 'Model invocation authority was not reported. Inspect the connection permissions and server spending limits before paid trials; do not assume authority from a successful login.\n');
 process.stdout.write(projectProfileFile
  ? `Niu connection verified. Profile "${saved.profile}" (${saved.origin}${saved.base_path}) saved in your private local configuration and pinned for this directory in ${projectProfileFile} (global active profile unchanged). No paid model calls were made.\n`
  : `Niu connection verified. Profile "${saved.profile}" (${saved.origin}${saved.base_path}) saved${saved.active?' and set active':''} in your private local configuration. No paid model calls were made.\n`);
} catch(error){
 process.stderr.write(`niu-login: ${error instanceof Error?error.message:'Authorization failed'}\n`);process.exitCode=1;
}

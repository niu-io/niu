#!/usr/bin/env node
import {homedir} from 'node:os';
import {join} from 'node:path';
import {
  removeProfile,
  resolveEffectiveProfile,
  useProfile,
  useProjectProfile,
} from '../src/auth/credentials.mjs';

const USAGE='Usage: niu-profile [list|current|use <name>|remove <name>] [--local|--project] [--credentials PATH] [--json]';

const args=process.argv.slice(2);
let credentials=process.env.NIU_CREDENTIAL_FILE?.trim() || join(homedir(),'.config','niu','credential.json');
let asJson=false;
let localOnly=false;
const positional=[];

try {
  for(let i=0;i<args.length;i++) {
    const arg=args[i];
    if(arg==='--json'){asJson=true;continue;}
    if(arg==='--local' || arg==='--project'){localOnly=true;continue;}
    if(arg==='--credentials'){
      if(!args[i+1] || args[i+1].startsWith('--')) throw new Error(USAGE);
      credentials=args[++i];
      continue;
    }
    if(arg.startsWith('--')) throw new Error(USAGE);
    positional.push(arg);
  }
  const command=positional[0] || 'list';
  if(command==='list'){
    if(positional.length>1) throw new Error(USAGE);
    const listed=await resolveEffectiveProfile(credentials,{cwd:process.cwd(),env:process.env});
    if(asJson){
      process.stdout.write(`${JSON.stringify(listed,null,2)}\n`);
    } else if(listed.profiles.length===0){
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
  } else if(command==='current'){
    if(positional.length>1) throw new Error(USAGE);
    const listed=await resolveEffectiveProfile(credentials,{cwd:process.cwd(),env:process.env});
    const active=listed.profiles.find(item=>item.active) || null;
    if(asJson){
      process.stdout.write(`${JSON.stringify({
        active_profile:listed.active_profile,
        active_source:listed.active_source,
        project_profile_file:listed.project_profile_file,
        profile:active,
      },null,2)}\n`);
    } else if(!active){
      if(listed.active_profile){
        process.stderr.write(`niu-profile: profile "${listed.active_profile}" (from ${listed.active_source}) is not saved yet. Run: npx @niu-io/agent-connect login --profile ${listed.active_profile}\n`);
      } else {
        process.stderr.write('niu-profile: no active Niu profile configured. Run `npx @niu-io/agent-connect login` (or `niu-login`) first.\n');
      }
      process.exitCode=1;
    } else {
      const sourceNote=listed.active_source==='project_local'
        ? ` (project-local: ${listed.project_profile_file})`
        : listed.active_source==='env_profile'
          ? ' (NIU_PROFILE)'
          : '';
      process.stdout.write(`${active.name}  ${active.origin}${active.base_path}${sourceNote}\n`);
    }
  } else if(command==='use'){
    if(positional.length!==2) throw new Error(USAGE);
    if(localOnly){
      const pinned=await useProjectProfile(credentials,positional[1],process.cwd());
      if(asJson){
        process.stdout.write(`${JSON.stringify(pinned,null,2)}\n`);
      } else {
        process.stdout.write(`Pinned Niu profile "${pinned.profile}" (${pinned.origin}${pinned.base_path}) for this directory in ${pinned.project_profile_file} (global active profile unchanged).\n`);
      }
    } else {
      const switched=await useProfile(credentials,positional[1]);
      if(asJson){
        process.stdout.write(`${JSON.stringify(switched,null,2)}\n`);
      } else {
        process.stdout.write(`Switched active Niu profile to "${switched.profile}" (${switched.origin}${switched.base_path}). Running MCP sessions will use this environment automatically.\n`);
      }
    }
  } else if(command==='remove'){
    if(positional.length!==2) throw new Error(USAGE);
    const removed=await removeProfile(credentials,positional[1]);
    if(asJson){
      process.stdout.write(`${JSON.stringify(removed,null,2)}\n`);
    } else {
      process.stdout.write(`Removed Niu profile "${removed.removed}".${removed.active_profile?` Active profile is now "${removed.active_profile}".`:' No active profile remains.'}\n`);
    }
  } else {
    throw new Error(USAGE);
  }
} catch(error) {
  process.stderr.write(`niu-profile: ${error instanceof Error?error.message:'Profile command failed'}\n`);
  process.exitCode=1;
}

#!/usr/bin/env node
import {homedir} from 'node:os';
import {join} from 'node:path';
import {listProfiles,removeProfile,useProfile} from '../src/auth/credentials.mjs';

const USAGE='Usage: niu-profile [list|current|use <name>|remove <name>] [--credentials PATH] [--json]';

const args=process.argv.slice(2);
let credentials=process.env.NIU_CREDENTIAL_FILE?.trim() || join(homedir(),'.config','niu','credential.json');
let asJson=false;
const positional=[];

try {
  for(let i=0;i<args.length;i++) {
    const arg=args[i];
    if(arg==='--json'){asJson=true;continue;}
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
    const listed=await listProfiles(credentials);
    if(asJson){
      process.stdout.write(`${JSON.stringify(listed,null,2)}\n`);
    } else if(listed.profiles.length===0){
      process.stdout.write('No Niu connection profiles saved. Run: niu-login --origin https://niu.io\n');
    } else {
      for(const item of listed.profiles){
        process.stdout.write(`${item.active?'*':' '} ${item.name}  ${item.origin}${item.base_path}${item.legacy?' (legacy credential.json)':''}\n`);
      }
    }
  } else if(command==='current'){
    if(positional.length>1) throw new Error(USAGE);
    const listed=await listProfiles(credentials);
    const active=listed.profiles.find(item=>item.active) || null;
    if(asJson){
      process.stdout.write(`${JSON.stringify({active_profile:active?.name ?? null,profile:active},null,2)}\n`);
    } else if(!active){
      process.stderr.write('niu-profile: no active Niu profile configured. Run niu-login first.\n');
      process.exitCode=1;
    } else {
      process.stdout.write(`${active.name}  ${active.origin}${active.base_path}\n`);
    }
  } else if(command==='use'){
    if(positional.length!==2) throw new Error(USAGE);
    const switched=await useProfile(credentials,positional[1]);
    if(asJson){
      process.stdout.write(`${JSON.stringify(switched,null,2)}\n`);
    } else {
      process.stdout.write(`Switched active Niu profile to "${switched.profile}" (${switched.origin}${switched.base_path}). Running MCP sessions will use this environment automatically.\n`);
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

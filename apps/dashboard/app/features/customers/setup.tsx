import { useLocale as useUILocale } from '@/shell/ui-locale';
import {useEffect,useRef,useState,type FormEvent} from 'react';
import {Link} from 'react-router';
import {IconEye, IconEyeOff, IconSparkles} from '@tabler/icons-react';
import {FormSectionSkeleton} from '@/components/PageSkeletons';
import {generateStrongPassword} from './customer-shared';
import {Button} from '@/components/ui/button';
import {Input} from '@/components/ui/input';
import {Label} from '@/components/ui/label';
import {Alert,AlertDescription} from '@/components/ui/alert';
import {Dialog,DialogContent,DialogHeader,DialogTitle} from '@/components/ui/dialog';
import {DropdownMenu,DropdownMenuTrigger,DropdownMenuContent,DropdownMenuRadioGroup,DropdownMenuRadioItem} from '@/components/ui/dropdown-menu';
import {workspaceSlugFromName,workspacePathSegment} from '@/shell/workspace-route';
import {loadAuthConfig} from '@/lib/auth-config';
import {listOperators,type Operator} from '@/features/operators/api';
import type {NiuAdminClient,CompanyMetadata,Workspace,MemberPasswordConfiguration} from '@niu-io/sdk/admin';

import {readPending,savePending,clearPending,type PendingCreation} from './pending';

type Props={onRestoreFocus?:()=>void;company:CompanyMetadata;token:string;client:NiuAdminClient;onClose:()=>void;onWorkspaceCreated:()=>void};
export default function CustomerSetup({company,token,client,onClose,onWorkspaceCreated,onRestoreFocus}:Props){
  const { t: uiT } = useUILocale();
 const signInAddress = new URL('/login', location.origin).href;
 const addressInput = useRef<HTMLInputElement>(null);
 const [copyState, setCopyState] = useState<'idle' | 'copied' | 'manual'>('idle');
 async function copyAddress() {
   try {
     await navigator.clipboard.writeText(signInAddress);
     setCopyState('copied');
   } catch {
     addressInput.current?.focus();
     addressInput.current?.select();
     setCopyState('manual');
   }
 }
 const [workspaces,setWorkspaces]=useState<Workspace[]>([]);const [owners,setOwners]=useState<Operator[]>([]);const [owner,setOwner]=useState('');
 const [writing,setWriting]=useState(false);
 const [setupRemedy,setSetupRemedy]=useState<'currency'|'payment'|null>(null);
 const [loading,setLoading]=useState(true);const [error,setError]=useState('');const [revision,setRevision]=useState(0);const [auth,setAuth]=useState<boolean|null>(null);
 useEffect(()=>{const controller=new AbortController();setLoading(true);setError('');setSetupRemedy(null);
  Promise.all([client.listWorkspaces({signal:controller.signal}),listOperators(token,company.id,controller.signal),loadAuthConfig({signal:controller.signal,force:revision>0})])
   .then(([workspaceResult,userResult,capability])=>{if(controller.signal.aborted)return;const saved=userResult.data.filter(user=>!user.revoked&&user.role==='owner'&&user.project_id===null);setWorkspaces(workspaceResult.data.filter(workspace=>workspace.organization_id===company.id));setOwners(saved);setOwner(current=>saved.some(user=>user.id===current)?current:saved.length===1?saved[0].id:'');setAuth(capability.password_login===true);})
   .catch(reason=>{if(!controller.signal.aborted){setError(reason instanceof Error?reason.message:'Could not read customer setup.');const detail=reason?.responseBody?.error;if(detail?.type==='payment_setup_required')setSetupRemedy(detail.code==='currency_required'?'currency':'payment');}})
   .finally(()=>{if(!controller.signal.aborted)setLoading(false);});
  return()=>controller.abort();
 },[client,token,company.id,revision]);
 const refresh=()=>setRevision(value=>value+1);
 return <Dialog open onOpenChange={open=>{if(!open&&!writing)onClose();}}><DialogContent aria-describedby={undefined} onCloseAutoFocus={event=>{if(onRestoreFocus){event.preventDefault();onRestoreFocus();}}} className="sm:max-w-2xl"><DialogHeader><DialogTitle className="min-w-0">{uiT("Set up")}{" "}{company.name}</DialogTitle></DialogHeader>
  {loading&&<FormSectionSkeleton fields={3} label={uiT("Reading saved setup…")}/>}
  {error&&<Alert variant="destructive"><AlertDescription>{error}{setupRemedy&&<Button asChild variant="outline"><Link to={setupRemedy==='currency'?'/admin/settings':'/admin/settings?tab=payments'} onClick={onClose}>{setupRemedy==='currency'?uiT("Configure platform currency"):uiT("Configure payment gateways")}</Link></Button>}<Button variant="outline" onClick={refresh}>{uiT("Reload setup")}</Button></AlertDescription></Alert>}
  {!loading&&!error&&<div className="space-y-3">
   <section className="space-y-3 rounded-xl bg-muted/55 p-4" aria-labelledby="customer-workspace-title"><h3 id="customer-workspace-title" className="font-semibold">{uiT("Workspace")}</h3>
    {workspaces.length?<ul className="space-y-2">{workspaces.map(workspace=><li className="[overflow-wrap:anywhere]" key={workspace.id}><Link className="underline underline-offset-4" to={`/workspaces/${workspacePathSegment(workspace,workspaces)}`} onClick={onClose}>{workspace.name}</Link></li>)}</ul>:<WorkspaceForm onBusy={setWriting} client={client} company={company} onCreated={saved=>{setWorkspaces([saved]);onWorkspaceCreated();}}/>}
   </section>
   <section className="space-y-3 rounded-xl bg-muted/55 p-4" aria-labelledby="customer-owner-title"><h3 id="customer-owner-title" className="font-semibold">{uiT("Account owner", "账户负责人")}</h3><p className="text-sm text-muted-foreground">{uiT("The owner can manage users and every workspace in this company, including shared funds.")}</p>
    {!owners.length?<OwnerForm onBusy={setWriting} client={client} company={company} onCreated={saved=>{setOwners([saved]);setOwner(saved.id);}} onRefresh={refresh}/>:<>
     {owners.length===1?<p className="[overflow-wrap:anywhere]">{owners[0].name}</p>:<DropdownMenu><DropdownMenuTrigger asChild><Button variant="outline">{owners.find(user=>user.id===owner)?.name??uiT("Choose an owner")}</Button></DropdownMenuTrigger><DropdownMenuContent align="start"><DropdownMenuRadioGroup value={owner} onValueChange={setOwner}>{owners.map(user=><DropdownMenuRadioItem key={user.id} value={user.id}>{user.name}</DropdownMenuRadioItem>)}</DropdownMenuRadioGroup></DropdownMenuContent></DropdownMenu>}
     {auth===false?<Alert><AlertDescription>{uiT("Password sign-in is disabled for this installation. Configure browser authentication before handing off access.")}{" "}<a className="underline" href={`${import.meta.env.BASE_URL}docs/deployment/single-container/#enable-member-sign-in`}>{uiT("Authentication setup")}</a></AlertDescription></Alert>:owner&&<PasswordSetup onBusy={setWriting} key={owner} client={client} owner={owner}/>}
    </>}
   </section>
   <section className="space-y-3 rounded-xl bg-muted/55 p-4" aria-labelledby="customer-handoff-title">
     <div className="grid gap-2">
       <Label id="customer-handoff-title" htmlFor="customer-sign-in-address">{uiT("Sign-in address", "登录地址")}</Label>
       <div className="flex flex-wrap items-center gap-2">
         <Input ref={addressInput} id="customer-sign-in-address" className="w-full sm:w-auto sm:min-w-40 sm:flex-1" readOnly value={signInAddress}/>
         <Button type="button" variant="outline" size="sm" onClick={() => void copyAddress()}>
           {copyState === 'copied' ? uiT("Copied", "已复制") : uiT("Copy address", "复制地址")}
         </Button>
       </div>
       {copyState === 'manual' && <p role="status" className="text-sm text-muted-foreground">{uiT("Select and copy the address manually.", "请手动复制登录地址。")}</p>}
     </div>
     <p className="text-sm text-muted-foreground">{uiT("Share this address with the owner. No invitation email is sent.", "请将登录地址发给负责人，系统不会发送邀请邮件。")}</p>
     <a className="text-sm underline underline-offset-4" href={`${import.meta.env.BASE_URL}docs/guides/api-quickstart/`}>{uiT("First request guide", "首次请求指南")}</a>
   </section>
  </div>}
  <div className="flex justify-end"><Button variant="outline" disabled={writing} onClick={onClose}>{uiT("Close")}</Button></div>
 </DialogContent></Dialog>;
}
function WorkspaceForm({client,company,onCreated,onBusy}:{client:NiuAdminClient;company:CompanyMetadata;onCreated:(workspace:Workspace)=>void;onBusy:(busy:boolean)=>void}){
  const { t: uiT } = useUILocale();
 const [,setPendingVersion]=useState(0);const scope='workspace:'+company.id;const cached=readPending(scope);const pending=useRef<PendingCreation|null>(cached?.slug?cached:null);
 const slugInput=useRef<HTMLInputElement>(null);const [slugTaken,setSlugTaken]=useState(false);
 useEffect(()=>{if(slugTaken)slugInput.current?.focus();},[slugTaken]);
 const [name,setName]=useState(pending.current?.name??'');const [slug,setSlug]=useState(pending.current?.slug??'');const [edited,setEdited]=useState(!!pending.current);const [busy,setBusy]=useState(false);const [error,setError]=useState('');
 async function submit(event:FormEvent){event.preventDefault();if(busy||!name.trim()||!slug||(pending.current&&(name.trim()!==pending.current.name||slug!==pending.current.slug)))return;pending.current??={name:name.trim(),slug,key:crypto.randomUUID()};setSlugTaken(false);setBusy(true);onBusy(true);setError('');
  try{savePending(scope,pending.current);const saved=await client.createWorkspace({organization_id:company.id,name:pending.current.name,slug:pending.current.slug},{idempotencyKey:pending.current.key});if(!saved?.id||saved.organization_id!==company.id||!saved.slug)throw new Error('Saved workspace could not be confirmed.');clearPending(scope);pending.current=null;onCreated(saved);}
  catch(reason){const failure=reason as {status?:number;responseBody?:{error?:{type?:string}}};const status=failure?.status;if(status===400||status===422||(status===409&&failure.responseBody?.error?.type==='workspace_slug_taken')){clearPending(scope);pending.current=null;setSlugTaken(status===409&&failure.responseBody?.error?.type==='workspace_slug_taken');setError(reason instanceof Error?reason.message:'Check the workspace name and slug.');}else setError('Creation is unconfirmed. Retry uses the same request. Reopen customer setup to inspect saved workspaces.');}finally{setBusy(false);onBusy(false);}
 }
 return <form onSubmit={submit} className="space-y-3"><div className="space-y-2"><Label htmlFor="customer-workspace-name">{uiT("Workspace name")}</Label><Input id="customer-workspace-name" required maxLength={200} disabled={busy} value={name} onChange={event=>{setName(event.target.value);if(!edited)setSlug(workspaceSlugFromName(event.target.value));}}/></div><div className="space-y-2"><Label htmlFor="customer-workspace-slug">{uiT("Slug")}</Label><Input ref={slugInput} id="customer-workspace-slug" required maxLength={48} pattern="[a-z0-9]+(-[a-z0-9]+)*" autoCapitalize="none" spellCheck={false} disabled={busy} value={slug} onChange={event=>{setEdited(true);setSlug(event.target.value);if(slugTaken){setSlugTaken(false);setError('');}}}/><p className="break-words text-sm text-muted-foreground">{uiT("Used in /workspaces/")}{slug||'<slug>'}{uiT(". Chinese names use pinyin.")}</p></div>{error&&<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}{pending.current&&(name.trim()!==pending.current.name||slug!==pending.current.slug)&&<Alert><AlertDescription>{uiT("The previous request may have succeeded. Check the saved list before starting a new request; otherwise you may create a duplicate.")} <Button type="button" variant="outline" onClick={()=>{clearPending(scope);pending.current=null;setError('');setPendingVersion(value=>value+1);}}>{uiT("Start a new request")}</Button></AlertDescription></Alert>}<Button disabled={busy||!name.trim()||!slug||slug==='default'||!!(pending.current&&(name.trim()!==pending.current.name||slug!==pending.current.slug))}>{busy?uiT("Creating…"):pending.current?uiT("Retry creation"):uiT("Create workspace")}</Button></form>;
}
function OwnerForm({client,company,onCreated,onRefresh,onBusy}:{client:NiuAdminClient;company:CompanyMetadata;onCreated:(owner:Operator)=>void;onRefresh:()=>void;onBusy:(busy:boolean)=>void}){
  const { t: uiT } = useUILocale();
 const [,setPendingVersion]=useState(0);const scope='owner:'+company.id;const pending=useRef<PendingCreation|null>(readPending(scope));
 const [name,setName]=useState(pending.current?.name??'');const [busy,setBusy]=useState(false);const [error,setError]=useState('');
 async function submit(event:FormEvent){event.preventDefault();if(busy||!name.trim()||(pending.current&&name.trim()!==pending.current.name))return;setBusy(true);onBusy(true);setError('');
  try{pending.current??={name:name.trim(),key:crypto.randomUUID()};savePending(scope,pending.current);
   const result=await client.createOperatorIdentity({organization_id:company.id,project_id:null,name:pending.current.name,role:'owner'},{idempotencyKey:pending.current.key});
   if(!result.operator?.id||result.operator.organization_id!==company.id||result.operator.project_id!==null||result.operator.role!=='owner'||result.operator.revoked)throw new Error('The saved owner is no longer available.');
   clearPending(scope);pending.current=null;onCreated(result.operator);
  }catch(reason){const status=(reason as {status?:number})?.status;if(status===400||status===422){clearPending(scope);pending.current=null;setError(reason instanceof Error?reason.message:'Check the owner name.');}else setError('Owner creation could not be confirmed. Retry uses the same saved request and never creates another user or session. Refresh users if this owner was changed or revoked.');}finally{setBusy(false);onBusy(false);}
 }
 return <form onSubmit={submit} className="space-y-3"><div className="space-y-2"><Label htmlFor="customer-owner-name">{uiT("Owner name")}</Label><Input id="customer-owner-name" required maxLength={200} disabled={busy} value={name} onChange={event=>setName(event.target.value)}/></div>{pending.current&&<p className="text-sm text-muted-foreground">{uiT("A saved creation request is awaiting confirmation. Retry will recover the same user.")}</p>}{error&&<Alert variant="destructive"><AlertDescription>{error}<Button type="button" variant="outline" disabled={busy} onClick={onRefresh}>{uiT("Refresh saved users")}</Button></AlertDescription></Alert>}{pending.current&&name.trim()!==pending.current.name&&<Alert><AlertDescription>{uiT("The previous request may have succeeded. Check the saved list before starting a new request; otherwise you may create a duplicate.")} <Button type="button" variant="outline" onClick={()=>{clearPending(scope);pending.current=null;setError('');setPendingVersion(value=>value+1);}}>{uiT("Start a new request")}</Button></AlertDescription></Alert>}<Button disabled={busy||!name.trim()||!!(pending.current&&name.trim()!==pending.current.name)}>{busy?uiT("Creating…"):pending.current?uiT("Retry owner creation"):uiT("Create owner")}</Button></form>;
}
function PasswordSetup({client,owner,onBusy}:{client:NiuAdminClient;owner:string;onBusy:(busy:boolean)=>void}){
  const { t: uiT, format: uiF } = useUILocale();
 const [editing,setEditing]=useState(false);
 const [saved,setSaved]=useState<MemberPasswordConfiguration|null>(null);const [email,setEmail]=useState('');const [password,setPassword]=useState('');const [showPassword,setShowPassword]=useState(false);const [revision,setRevision]=useState(0);
 const [busy,setBusy]=useState(false);const [loading,setLoading]=useState(true);const [locked,setLocked]=useState(false);const [error,setError]=useState('');const [notice,setNotice]=useState('');
 const [resetLinkUrl,setResetLinkUrl]=useState('');const [copiedResetLink,setCopiedResetLink]=useState(false);const [issuingLink,setIssuingLink]=useState(false);
 useEffect(()=>{const controller=new AbortController();setLoading(true);setError('');setSaved(null);setResetLinkUrl('');
  client.getMemberPasswordConfiguration(owner,{signal:controller.signal}).then(result=>{if(controller.signal.aborted)return;if(typeof result.configured!=='boolean'||(result.configured&&(!result.email||!Number.isSafeInteger(result.revision)||result.revision<1)))throw new Error('Invalid sign-in configuration.');setSaved(result);if(!locked)setEmail(result.email??'');setEditing(!result.configured);setLocked(false);}).catch(reason=>{if(!controller.signal.aborted)setError(reason instanceof Error?reason.message:'Could not read sign-in configuration.');}).finally(()=>{if(!controller.signal.aborted)setLoading(false);});return()=>controller.abort();
 },[client,owner,revision]);
 async function issueOneTimeResetLink(){
  if(issuingLink||busy||!saved?.configured)return;
  setIssuingLink(true);onBusy(true);setError('');setNotice('');
  try{
   const issued=await client.issueMemberPasswordReset(owner);
   const url=`${window.location.origin}/reset-password#token=${issued.token}`;
   setCopiedResetLink(false);
   setResetLinkUrl(url);
   setNotice(uiT('One-time password reset link created (valid 1 hour). Share directly; no plaintext password is created.','一次性设密 / 重置链接已生成（1 小时内有效），直接发给本人即可，无需明文密码。'));
  }catch(reason){
   setError(reason instanceof Error?reason.message:uiT('Could not create one-time reset link.','无法生成一次性重置链接。'));
  }finally{setIssuingLink(false);onBusy(false);}
 }
 async function submit(event:FormEvent){event.preventDefault();if(busy||loading||locked||!saved)return;setBusy(true);onBusy(true);setError('');setNotice('');
  try{const result=await client.setMemberPassword(owner,{email,password,expected_revision:saved.revision});if(result.revision!==(saved.revision??0)+1)throw new Error('Password save could not be confirmed.');setSaved({configured:true,email:email.trim().toLowerCase(),revision:result.revision});setPassword('');setEditing(false);setNotice('Sign-in configured. Previous sessions have been revoked. Verify owner sign-in before handoff.');}
  catch(reason){const status=(reason as {status?:number})?.status;if(status===400||status===422){setError(reason instanceof Error?reason.message:'Check the email and password.');}else{setLocked(true);setPassword('');setError('The password save could not be confirmed. Reload the saved configuration before an explicit new reset. A newer revision does not prove which password was saved.');}}finally{setBusy(false);onBusy(false);}
 }
 if(saved?.configured&&!editing)return <div className="space-y-3"><p className="text-sm">{uiT("Password sign-in configured for")}{" "}{saved.email}.</p>{notice&&<p role="status" className="text-sm">{notice}</p>}{error&&<Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}{resetLinkUrl&&<div className="flex items-center gap-2"><Input readOnly value={resetLinkUrl} aria-label={uiT("One-time reset link","一次性设密链接")} className="font-mono text-xs"/><Button type="button" variant="outline" size="sm" className="shrink-0" onClick={()=>{void navigator.clipboard?.writeText(resetLinkUrl).then(()=>{setCopiedResetLink(true);window.setTimeout(()=>setCopiedResetLink(false),2000);});}}>{copiedResetLink?uiT("Copied","已复制"):uiT("Copy","复制")}</Button></div>}<div className="flex flex-wrap gap-2"><Button type="button" disabled={issuingLink} onClick={()=>void issueOneTimeResetLink()}>{issuingLink?uiT("Generating…","生成中…"):uiT("Issue one-time reset link","生成一次性设密链接")}</Button><Button type="button" variant="outline" onClick={()=>setEditing(true)}>{uiT("Set password manually","手动设置密码")}</Button></div></div>;
 return <form onSubmit={submit} className="space-y-3">{loading?<FormSectionSkeleton fields={2} label={uiT("Reading sign-in configuration…")}/>:saved&&<p className="text-sm">{saved.configured?uiF("Password sign-in configured for {0}.", [saved.email]):uiT("Password sign-in is not configured yet.")}</p>}<div className="space-y-2"><Label htmlFor="customer-owner-email">{uiT("Owner email")}</Label><Input id="customer-owner-email" type="email" required maxLength={254} autoComplete="off" disabled={busy||loading||!saved} value={email} onChange={event=>setEmail(event.target.value)}/></div><div className="space-y-2"><div className="flex items-center justify-between gap-2"><Label htmlFor="customer-owner-password">{saved?.configured?uiT("New password"):uiT("Password")}</Label><Button type="button" variant="ghost" size="sm" className="h-6 px-2 text-xs" disabled={busy||loading||!saved} onClick={()=>{setPassword(generateStrongPassword());setShowPassword(true);}}><IconSparkles size={13} aria-hidden="true"/><span>{uiT("Generate", "随机生成")}</span></Button></div><div className="relative"><Input id="customer-owner-password" type={showPassword?'text':'password'} required minLength={8} maxLength={256} autoComplete="new-password" className="pr-9 font-mono text-sm" disabled={busy||loading||!saved} value={password} onChange={event=>setPassword(event.target.value)}/><Button type="button" variant="ghost" size="icon-sm" className="absolute right-1 top-1/2 h-7 w-7 -translate-y-1/2 text-muted-foreground" aria-label={showPassword?uiT("Hide password", "隐藏密码"):uiT("Show password", "显示密码")} onClick={()=>setShowPassword(value=>!value)}>{showPassword?<IconEyeOff size={15} aria-hidden="true"/>:<IconEye size={15} aria-hidden="true"/>}</Button></div><p className="text-sm text-muted-foreground">{uiT("At least 8 characters. A reset signs the owner out of existing sessions.")}</p></div>{error&&<Alert variant="destructive"><AlertDescription>{error}{(locked||!saved)&&<Button type="button" variant="outline" disabled={busy||loading} onClick={()=>setRevision(value=>value+1)}>{uiT("Reload configuration")}</Button>}</AlertDescription></Alert>}{notice&&<p role="status" className="text-sm">{notice}</p>}<Button disabled={busy||loading||locked||!saved||!email||Array.from(password).length<8}>{busy?uiT("Saving…"):saved?.configured?uiT("Reset password"):uiT("Configure sign-in")}</Button></form>;
}

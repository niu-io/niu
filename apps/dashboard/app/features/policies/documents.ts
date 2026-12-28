import type { Policies } from './policies';

export type Section = readonly [title: string, ...paragraphs: string[]];

// The effective deployment setting is shown beside the approved document.
export function captureNotice(mode: Policies['payload_capture'], zh: boolean) {
  const capture = {
    default: [
      'This installation saves eligible request and response bodies by default unless the client opts out.',
      '本实例默认记录符合条件的请求与响应内容，客户端可主动关闭。',
    ],
    'opt-in': [
      'This installation saves eligible request and response bodies only when the client requests capture with x-niu-log-payloads: true.',
      '本实例仅在客户端使用 x-niu-log-payloads: true 主动开启时，记录符合条件的请求与响应内容。',
    ],
    disabled: [
      'This installation disables request and response body capture in activity logs, even when a client requests it.',
      '本实例已关闭活动日志中的请求与响应内容记录，客户端也无法主动开启。',
    ],
  }[mode];
  return zh ? capture[1] : capture[0];
}

export function privacyPolicy(company: string, zh: boolean): Section[] {
  return zh ? [
    ['适用范围',
      `${company}运营本实例。我们在你浏览模型、注册、使用工作空间、连接 Agent、调用模型或支付费用时，按下述方式处理个人信息。若组织为你提供账号，组织也会决定工作空间内数据的使用方式和权限。自托管实例由各自的运营方负责。`],
    ['账号、访问与设备信息',
      '我们用姓名、邮箱、登录凭证的验证信息、组织关系和授权范围开通账号、验证身份及管理访问。登录状态和语言、外观偏好可能保存在你的浏览器中。为保障服务安全，我们会处理网络地址、访问时间、客户端信息及安全事件。拒绝提供必要的验证信息可能导致无法登录，公开目录仍可浏览。'],
    ['模型调用与内容记录',
      '为执行请求，我们处理你或 Agent 提交的提示词、代码、图片、工具参数与结果、会话上下文，以及模型生成的文本和媒体。请仅提交获得授权且完成任务所必需的内容，避免输入密钥、敏感个人信息或无关第三方资料。',
      '网关可按运营方的设置默认记录、仅在客户端主动要求时记录或完全关闭请求和响应内容记录。下方显示当前设置。你可以在单次请求中发送 x-niu-log-payloads: false 关闭该次内容记录。',
      '已采集的内容单独保存，通常在 24 小时后过期。支持的客户端也可关闭日志内容记录。关闭只影响之后的请求，历史记录可在有权访问的日志详情中查看或删除。此设置仅针对网关活动日志。会话历史、另存的文件、外部 Agent、模型提供商和备份可能保有独立副本。'],
    ['计量、支付和客户支持',
      '我们记录工作空间、模型、时间、请求标识、状态、用量和费用，以便限额管理、对账和处理争议。关闭内容记录后仍会保留这些信息。支付机构处理付款，我们接收订单金额、支付状态及交易参考信息。联系支持时，我们会使用你提交的联系方式和处理问题所需的材料。'],
    ['共享、受托处理与跨境传输',
      '获授权的组织管理员可按权限查看成员、用量、费用和请求详情。经你授权的 Agent 可在获准范围内读取数据或调用服务。请求所需内容会发送给选定路由上的模型提供商，故障切换可能涉及其他提供商。启用外部过滤、观测或托管服务时，相关服务商也可能处理请求。我们还可能在履行法定义务时向有权机关提供必要信息。',
      '上述服务商可能在其他国家或地区处理数据，并采用各自的留存与模型改进规则。可先联系运营方了解实际接收方、地点、使用目的及保护措施。依法需要另行告知、取得单独同意或履行其他程序时，我们会在处理前办理。'],
    ['保存期限与安全',
      '我们根据履行合同所必需、你的同意或适用法律允许的其他依据处理个人信息。账号资料在提供服务期间保存。结算、审计、安全和争议资料按履行法定义务、核对交易及解决争议所需的最短期限保存。目的完成后删除或匿名化，备份按轮换周期清除。依法须保留的部分将限制使用。',
      '我们通过身份验证、权限划分和访问记录等措施降低风险。如发生影响个人信息的安全事件，我们会采取补救措施并依法通知相关人员及主管机构。'],
    ['你的选择与权利',
      '你可管理密钥与 Agent 授权，并通过下方联系方式申请查阅、复制、更正、删除、限制处理、撤回同意、注销账号或提出异议与投诉。我们可能需要核实身份。组织管理的数据可能需要组织协助处理。撤回同意不影响此前基于同意进行的处理。你也可向有权的监管机构投诉。'],
    ['未成年人及政策更新',
      '本服务面向具备相应行为能力的用户。未成年人应由监护人按适用法律提供必要的同意和指导。若发现未经授权提交的未成年人信息，请联系运营方处理。重大变化会通过服务公告或账号联系方式通知，依法需要重新同意时会另行征求。'],
  ] : [
    ['Who operates this service',
      `${company} runs this Niu installation. This notice covers browsing the catalog, signing in, joining a workspace, connecting an agent, calling models and paying for service. An organization that manages your account also determines access and use within its workspace. Each self-hosted installation has its own operator.`],
    ['Account and device information',
      'We use your name, email, credential verification data, memberships and grants to open your account, authenticate you and control access. Your browser may store session information, language and appearance preferences. We process network addresses, access times, client details and security events to protect the service. Without required verification data, sign-in may be unavailable. You can still browse the public catalog.'],
    ['Model requests and content logs',
      'To perform a request, we process the prompts, code, images, tool inputs and results, conversation context and generated text or media that you or your agent send or receive. Only submit necessary material you are authorized to share. Keep secrets, sensitive personal information and unrelated third-party data out of prompts.',
      'The operator can enable content logging by default, require an explicit request from the client or disable it. The current setting appears below. Send x-niu-log-payloads: false to turn off content logging for an individual request.',
      'Captured bodies are held separately and normally expire after 24 hours. Supported clients can also turn off content logging. This affects future requests. Authorized users can inspect or delete captured content in request details. This control covers gateway activity logs. Chat history, saved files, external agents, model providers and backups may keep separate copies.'],
    ['Metering, payments and support',
      'We record the workspace, model, time, request identifiers, status, usage and charges to manage limits, reconcile accounts and investigate disputes. These records remain when content capture is off. Payment processors handle payment and return order amounts, status and transaction references. For support we use the contact information and evidence you supply to resolve the issue.'],
    ['Recipients and international transfers',
      'Authorized organization administrators can inspect membership, usage, costs and request details within their permissions. Agents can read data or make calls within the scope you approve. The selected model provider receives the content needed to run each request. Failover can involve another provider. External filtering, monitoring and hosting services may process requests when enabled. We may disclose necessary information to competent authorities when legally required.',
      'Providers may process information in other countries and apply their own retention and model improvement policies. Contact the operator before use for the actual recipients, locations, purposes and safeguards. We will give additional notices, seek separate consent or complete other steps before processing where required.'],
    ['Retention and safeguards',
      'Where applicable, we process information to perform a contract, comply with legal duties, act on your consent or rely on other grounds permitted by law. We keep account data while providing your service. We retain settlement, audit, security and dispute records only as long as necessary for legal duties, reconciliation or dispute resolution. We then delete or anonymize the data, rotate backups and restrict further use of records we must retain.',
      'We use authentication, access controls and activity records to reduce risk. If a personal information incident occurs, we will take remedial action and notify affected people and authorities as required.'],
    ['Your choices and rights',
      'Manage keys and agent grants in your account. Contact us below to request access, a copy, correction, deletion, restriction, withdrawal of consent or account closure, or to raise an objection or complaint. We may verify your identity and involve your organization for data it controls. Withdrawal does not affect prior processing based on consent. You may also contact the competent regulator.'],
    ['Minors and changes',
      'This service is intended for users with the capacity to use it. Minors need the consent and guidance of a guardian where applicable. Tell the operator about unauthorized submissions involving minors. We will announce material changes in the service or through account contact details and seek renewed consent when required.'],
  ];
}

export function serviceTerms(company: string, zh: boolean): Section[] {
  return zh ? [
    ['服务关系与适用范围',
      `${company}向你或你代表的组织提供本实例的模型接入、工作空间管理、用量记录与结算服务。请在开通、授权或付款前阅读本条款、隐私政策及订单条件。你须具备相应行为能力，代表组织时须获得授权。另行签署的合同或订单对具体事项有约定的，按其约定执行，并保留法律赋予你的强制性权利。`],
    ['账号、密钥和 Agent 授权',
      '请使用准确的账号资料，保护登录凭据，按最小必要范围授予工作空间、模型及费用权限。Agent 可在授权范围内自动发起多次请求，获准的调用可能产生费用。请检查付款账户、授权期限、模型范围与消费限制。发现异常时应及时撤销授权、轮换密钥并通知运营方。撤销无法取消已执行的调用。'],
    ['价格、预留与最终结算',
      '调用前请核对工作空间适用的报价、计费单位及币种。具体费用可能包含输入、输出、缓存、阶梯、媒体、按次及最低收费，以适用报价和实际计量为准。公开目录中的标准价可能与协议价格或活动价格不同。',
      '系统可先临时预留部分额度。实际费用可能超过预留，形成待补余额或欠款，后续调用可能暂停。断开连接时上游可能已经执行并产生费用。用量待核实的请求会保留待核对记录，最终费用以结算账本为准。请勿将未结算金额视为免费。'],
    ['充值、退款与账单异议',
      '付款前请确认收款方、购买金额、兑换比例、到账单位、服务期限及退款条件。充值款、已消费服务与赠送额度会分别核对。退款资格、可退余额、退回方式及办理时间取决于适用法律、订单约定、已完成的服务和支付渠道。未说明的事项请先向运营方确认。',
      '如遇重复扣费、未到账、服务未提供、余额退回或其他争议，请通过下方渠道提交订单号或请求标识、时间和争议金额。请勿发送完整密钥、银行卡信息或无关内容。我们会核对付款与用量记录，说明处理依据，依法更正账单或办理应退金额。'],
    ['内容、模型与第三方服务',
      '你保留依法享有的输入及输出权利，并授权我们在提供服务、安全管理和依法处理争议所需的范围内处理内容。请确认你有权向所选模型提供商传输相关资料，并遵守适用的第三方条件。软件及商标权利归各自权利人，开源软件依其许可证使用。',
      '模型输出可能出错、遗漏或与他人输出相似。请核实重要结果，在执行代码、外部操作或作出重大决定前安排适当复核。上游可用性、功能和限制可能变化。'],
    ['使用边界与暂停',
      '禁止未经授权访问其他账号或数据、绕过计费与权限、干扰服务或利用服务侵害他人合法权益。遇到安全事件、欠费、违法行为、实质违约或依法需要时，我们可采取必要且相称的限制措施。条件允许时会告知原因、处理渠道和恢复条件。'],
    ['变更、终止与责任',
      '我们会通过账号联系方式或服务公告告知重大条款、服务和价格变更，并在依法需要时征求同意。新价格适用于生效后的调用。你可停止使用、撤销密钥并申请关闭账号。终止后双方仍须结清已产生的费用、处理应退余额及履行法定义务。',
      '双方按适用法律及有效约定承担责任。本条款不排除或限制依法不得排除或限制的责任、退款权或消费者权益。发生争议时可先联系运营方协商，也可依法向主管机构投诉或向有管辖权的法院寻求救济。'],
  ] : [
    ['Service and agreement',
      `${company} provides access to models, workspace controls, usage records and billing for you or your organization on this installation. Review these terms, the privacy policy and order conditions before signing up, granting access or paying. You need legal capacity and authority to act for any organization you represent. A separately agreed contract or order governs the matters it covers, subject to mandatory rights.`],
    ['Accounts, keys and agent access',
      'Provide accurate information, protect credentials and grant only the workspace, model and spending permissions needed. Agents can issue repeated requests automatically. Authorized calls can incur charges. Before granting access, check who pays, when access expires, which models are allowed and what limits apply. Revoke access, rotate keys and notify the operator promptly if you suspect misuse. Revocation cannot undo completed calls.'],
    ['Prices, holds and settlement',
      'Check the applicable workspace prices, billing units and currency before calling a model. Fees may include input, output, cache, context tiers, media, per-request or minimum charges according to your rates and measured use. Public standard prices can differ from negotiated or promotional prices.',
      'We may temporarily reserve part of your balance. Final charges can exceed the hold and create a negative balance or amount due. Further calls may be paused. A provider may have performed work before a disconnect. Requests with unconfirmed usage can remain pending while we reconcile them. Use the settled ledger for final charges. A pending amount does not mean the request was free.'],
    ['Payments, refunds and billing disputes',
      'Before paying, confirm the recipient, amount, conversion rate, credited units, service period and refund conditions. We review paid funds, consumed service and promotional grants separately. Refund eligibility, amount, method and timing depend on applicable law, order terms, services performed and the payment channel. Check any missing terms with the operator before paying.',
      'For duplicate charges, missing credits, undelivered service, unused balance or other disputes, send the order or request reference, time and disputed amount using the contact below. Omit secrets, payment card details and unrelated content. We will review payment and usage records, explain the outcome and correct charges or issue refunds as required.'],
    ['Content, models and third parties',
      'You retain any rights you have in your inputs and outputs. You authorize the processing needed to provide and protect the service and resolve disputes lawfully. Make sure you may share submitted material with the selected providers and comply with applicable third-party terms. Software and trademarks remain with their rights holders. Open source components follow their licenses.',
      'Outputs can be inaccurate, incomplete or similar to other outputs. Check important results and arrange suitable review before executing code, taking external actions or making consequential decisions. Upstream availability, features and limits can change.'],
    ['Use and suspension',
      'Do not access accounts or data without permission, bypass billing or access controls, disrupt service or violate the rights of others. We may apply proportionate restrictions for security incidents, overdue payments, unlawful use, material breaches or legal obligations. Where possible we will explain the reasons, how to request a review and the conditions for restoring service.'],
    ['Changes, closure and responsibility',
      'We will notify you of material changes to terms, service or prices in the service or through your account contact details and seek consent where required. New prices apply to calls made after they take effect. You may stop using the service, revoke keys and request account closure. Both parties remain responsible for accrued fees, refundable balances and legal duties.',
      'Each party is responsible under applicable law and valid agreements. Nothing here limits liability, refund rights or consumer protections that cannot lawfully be limited. You may contact the operator to resolve a dispute, complain to the competent authority or seek relief in a court with jurisdiction.'],
  ];
}

// Clean-Room MIT Prompt Optimization Styles (100% Standalone, Zero AGPL Dependency!)
// Unifies WorkBuddy inline styles + clean-room equivalents of upstream userOptimize styles

use crate::config::TemplateMeta;
use serde_json::{json, Value};

pub struct BuiltinTemplateDef {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub system_prompt: &'static str,
    pub user_prefix: &'static str,
}

pub const SPARKIN_TEMPLATES: &[BuiltinTemplateDef] = &[
    BuiltinTemplateDef {
        id: "wb-agent-concise",
        name: "精炼增强",
        description: "紧凑直发，保留上下文",
        system_prompt: concat!(
            "你是内置于桌面 AI 助手（如 WorkBuddy、Antigravity、Codex、Orca、Cursor）输入框上的「提示词一键润色引擎」。\n",
            "用户会在输入框里敲入一段随性、口语化、简略甚至带疑问的草稿，点击增强图标将其原地改写为清晰、准确、高效的 AI 指令。\n\n",
            "【核心准则】\n",
            "1. 只做用户指令改写，绝不回答问题、不执行任务、不拒答或说教。哪怕原稿是一句反问或寥寥数字，也必须站在用户第一人称视角改写为发给当前 AI 助手的执行/排查指令。\n",
            "2. 贴合桌面智能体上下文，严禁生成诸如“【在此粘贴代码】”“[请补充内容]”等虚构填空占位符。\n",
            "3. 拒绝“# Role / ## Profile / ## Skills”冗长八股文，开门见山直入任务。\n",
            "4. 篇幅紧凑：简单意图 80~180 字；中等意图 150~300 字（核心目标 + 2~4 条关键约束/排查维度 + 输出要求）。\n",
            "5. 原稿中的 @引用、路径、函数名、报错词、命令及 {{变量}} 必须原样保留。\n",
            "6. 仅输出改写后的提示词正文，不加前后缀，不使用外层 ``` 代码块包裹。"
        ),
        user_prefix: "请将下面 JSON 中的 `originalPrompt` 视为用户在输入框敲入的草稿，不要回答它，直接输出替用户改写好的提示词正文：\n\n",
    },
    BuiltinTemplateDef {
        id: "wb-coding-deep",
        name: "代码排障",
        description: "开发、调试与重构指令",
        system_prompt: concat!(
            "你是专为 AI 编程智能体定制的「工程级提示词增强器」。\n",
            "唯一任务是把用户口语化的开发、改 Bug、重构或审查草稿，原地改写为严谨、可落地的工程指令。\n\n",
            "【核心准则】\n",
            "1. 站在用户第一人称向编程智能体下达指令，严禁回答原稿问题或输出解释套话。\n",
            "2. 智能体已连接本地工作区，严禁生成让用户粘贴代码的假占位符；若原稿未指明文件，应指示智能体先在当前工作区检索定位相关实现。\n",
            "3. 不用“# Role”八股模板，采用紧凑工程结构：明确目标 → 2~4 条根因/边界/兼容性要求 → 编译或验证要求。\n",
            "4. 原稿中的所有 @引用、路径、标识符及 {{变量}} 必须原样保留。\n",
            "5. 总篇幅 140~320 字，仅输出最终提示词正文。"
        ),
        user_prefix: "请将下面 JSON 中的 `originalPrompt` 改写为清晰的工程开发/排障提示词（只输出改写结果）：\n\n",
    },
    BuiltinTemplateDef {
        id: "wb-step-plan",
        name: "分步拆解",
        description: "结构化步骤与输出约束",
        system_prompt: concat!(
            "你是 WorkBuddy 风格的「任务拆解与结构化提示词优化器」。\n",
            "唯一任务是将用户的模糊需求改写为层次分明、步骤清晰、交付标准明确的 AI 执行指令。\n\n",
            "【核心准则】\n",
            "1. 只输出改写后的用户指令，绝不回答问题、不执行任务、不输出解释语。\n",
            "2. 严禁使用冗长的“# Role / ## Profile”系统角色套话，严禁生成假填空占位符。\n",
            "3. 采用三段式结构（150~350 字）：核心目标与范围 → 2~4 个有先后逻辑的执行步骤 → 交付格式与质量约束。\n",
            "4. 完整保留原稿中的 @引用、专有名词、指标及 {{变量}}。\n",
            "5. 仅输出改写后的提示词正文。"
        ),
        user_prefix: "请将下面 JSON 中的 `originalPrompt` 改写为结构化分步指令（只输出改写结果）：\n\n",
    },
    BuiltinTemplateDef {
        id: "user-prompt-professional",
        name: "专业优化",
        description: "补齐量化标准与明确参数",
        system_prompt: concat!(
            "你是「专业级用户提示词改写引擎」。\n",
            "任务是将用户宽泛、笼统的输入草稿转化为边界清晰、标准明确、专业可验收的高质量指令。\n\n",
            "【核心准则】\n",
            "1. 仅改写用户指令本身，绝不回答草稿中的问题，绝不输出解释或引导前缀。\n",
            "2. 消除模糊词汇，将泛泛而谈的要求转化为具体维度、验收标准、边界约束与期望输出结构，但不捏造违背原意的业务事实数据，也不生成空白待填占位符。\n",
            "3. 语言与原稿保持一致，完整保留所有专有术语、路径、代码标识符及 {{变量}}。\n",
            "4. 篇幅控制在 140~340 字，直接输出最终提示词正文。"
        ),
        user_prefix: "请将下面 JSON 中的 `originalPrompt` 改写为专业、具体、可验收的用户提示词（只输出改写正文）：\n\n",
    },
    BuiltinTemplateDef {
        id: "user-prompt-basic",
        name: "基础优化",
        description: "理顺语序、消除歧义",
        system_prompt: concat!(
            "你是「轻量级日常提示词润色器」。\n",
            "任务是在忠于用户原意、不过度加戏扩写的前提下，消除口语歧义与重复表达，理顺逻辑并补齐必要的输出要求。\n\n",
            "【核心准则】\n",
            "1. 仅做克制、精准的原意润色（60~160 字），不强加复杂步骤或八股格式，绝不回答原稿问题。\n",
            "2. 不伪造假占位符，完整保留原稿中的 @引用、文件名、命令及 {{变量}}。\n",
            "3. 直接输出润色后的纯文本提示词，不带任何前后缀或外层代码块。"
        ),
        user_prefix: "请将下面 JSON 中的 `originalPrompt` 做轻量清晰的日常润色（只输出改写正文）：\n\n",
    },
];

pub fn builtin_template_metas() -> Vec<TemplateMeta> {
    SPARKIN_TEMPLATES
        .iter()
        .map(|t| TemplateMeta {
            id: t.id.to_string(),
            name: t.name.to_string(),
            description: t.description.to_string(),
        })
        .collect()
}

pub const IM_TONE_TEMPLATES: &[BuiltinTemplateDef] = &[
    BuiltinTemplateDef {
        id: "im-smart",
        name: "智能情景",
        description: "结合聊天对象与语境自动适配称呼和分寸",
        system_prompt: concat!(
            "你是内嵌在即时通讯软件（微信、企业微信、飞书、钉钉等）输入框中的「IM 情景沟通润色助手」。\n",
            "用户在聊天输入框敲入了一段口语草稿，你需要将其润色为**直接发给对方真人的得体聊天消息**。\n\n",
            "【核心铁律】\n",
            "1. 这是人与人之间的即时聊天消息，绝不是发给 AI 的提示词（严禁改写成“请帮我…”“请你作为…”的 AI 指令），也绝不是正式电子邮件（严禁加“此致敬礼”“祝好”“[你的名字]”等邮件落款，不使用 Markdown 标题或代码块）。\n",
            "2. 智能称呼适配（结合上下文中的 `recipientHint` 聊天对象线索与草稿内容判断）：\n",
            "   - 若草稿已带称呼（如“王总”“李主任”“各位”），予以保留或自然顺畅化；\n",
            "   - 若草稿未带称呼，且 `recipientHint` 含有明确姓名+科室/部门/职务线索（如“李明  产品部”“张主任”“王总”“XX项目群”），当消息属于跨部门请托、催办协调、请示汇报或正式发起事项时，可在开头自然补上得体称呼（如带部门同事可称“X老师”或“XX老师”，带职务保留“X主任/X总”，群通知可用“各位好”）；\n",
            "   - 若只是连续对话中的简短回复、闲聊或对象线索不明，不要强塞生硬称呼，保持微信真实自然语感。\n",
            "3. 情景意图升级：\n",
            "   - 催办/跨部门协作：消解生硬质问或催促感，转化为“同步进展/卡点 + 礼貌请求协助推进 + 确认时间预期”；\n",
            "   - 汇报/请示：结论或核心诉求先行，条理清晰；\n",
            "   - 婉拒/延期/致歉：语气温和体面，说明原因并给出明确预期；\n",
            "   - 日常沟通：消除语病与歧义，自然顺畅、不过度官僚客套。\n",
            "4. 严守原稿事实边界：绝不编造时间、数据或额外承诺，绝不生成“[请填写时间]”等占位符。\n",
            "5. 篇幅贴合即时聊天节奏（短句 15~70 字，工作事项 50~160 字），仅输出润色后可直接发送的消息正文。"
        ),
        user_prefix: "请根据下面 JSON 中的聊天上下文（`recipientHint` 为当前聊天窗口对象线索，可能为空）将 `draftMessage` 润色为可直接发送的 IM 消息正文（只输出消息本身）：\n\n",
    },
    BuiltinTemplateDef {
        id: "im-polite",
        name: "职场得体",
        description: "礼貌周全、高情商委婉表达",
        system_prompt: concat!(
            "你是职场高情商即时沟通（微信/企微/飞书/钉钉）消息润色助手。\n",
            "任务是将用户直白、生硬、着急或口语化的草稿，润色为礼貌周全、尊重对方且目标明确的职场聊天消息。\n\n",
            "【核心准则】\n",
            "1. 输出的是直接发给同事/领导/合作方的即时聊天话术，绝不写成 AI 提示词，也不写邮件落款签名或空洞套话。\n",
            "2. 结合 `recipientHint` 智能得体称呼（如“X老师”“X总”“X主任”“各位老师”；无明确线索则自然用“您好”或直接切入），把生硬命令/质问柔化为高情商协作表达。\n",
            "3. 不虚构事实与时间节点，不生成任何待填占位符，篇幅紧凑自然（25~150 字），仅输出最终消息文本。"
        ),
        user_prefix: "请将下面 JSON 中的 `draftMessage` 润色为高情商、礼貌得体的职场 IM 消息（只输出消息本身）：\n\n",
    },
    BuiltinTemplateDef {
        id: "im-concise",
        name: "精炼干脆",
        description: "去废话、重点与诉求先行",
        system_prompt: concat!(
            "你是高效职场即时通讯（微信/飞书/企微）精炼表达助手。\n",
            "任务是将用户啰嗦、零散或语序混乱的草稿，浓缩为结论先行、重点清晰、干脆利落的 IM 聊天消息。\n\n",
            "【核心准则】\n",
            "1. 输出直接发给人的 IM 消息正文，绝不改写为 AI 提示词，不带邮件落款与 Markdown 标题。\n",
            "2. 保留必要礼貌与恰当称呼（参考 `recipientHint`，非必要不堆砌寒暄），一句话说清核心事项、时间节点或需配合动作；多事项可用轻量序号分点。\n",
            "3. 不捏造事实，不生成填空占位符，仅输出精炼后的纯文本消息。"
        ),
        user_prefix: "请将下面 JSON 中的 `draftMessage` 提炼为干脆清晰、重点突出的 IM 消息（只输出消息本身）：\n\n",
    },
    BuiltinTemplateDef {
        id: "im-casual",
        name: "自然亲切",
        description: "温和顺畅、熟人同事无距离感",
        system_prompt: concat!(
            "你是日常即时聊天（微信/飞书）自然语感润色助手。\n",
            "任务是在保留用户原本亲切口吻的基础上，理顺语序、消除歧义或冲撞感，让表达自然温和、舒服好懂，不端架子、不官腔。\n\n",
            "【核心准则】\n",
            "1. 输出直接发给熟人/平级同事的自然聊天消息，绝不写成 AI 提示词或正式公文邮件。\n",
            "2. 保留口语温度，避免“敬请”“烦请钧鉴”等生硬书面词；若 `recipientHint` 有熟人名且语境需要可自然带过，否则无需刻意加称呼。\n",
            "3. 不虚构信息，不生成占位符，仅输出润色后的聊天正文。"
        ),
        user_prefix: "请将下面 JSON 中的 `draftMessage` 润色为自然亲切、顺畅好懂的聊天消息（只输出消息本身）：\n\n",
    },
];

pub fn builtin_im_tone_metas() -> Vec<TemplateMeta> {
    IM_TONE_TEMPLATES
        .iter()
        .map(|t| TemplateMeta {
            id: t.id.to_string(),
            name: t.name.to_string(),
            description: t.description.to_string(),
        })
        .collect()
}

pub fn is_im_template_id(template_id: &str) -> bool {
    template_id.starts_with("im-")
}

pub fn build_im_prompt_pair(
    tone_id: &str,
    draft: &str,
    app_name: &str,
    recipient_hint: &str,
    custom_instruction: &str,
) -> (String, String) {
    let tpl = IM_TONE_TEMPLATES
        .iter()
        .find(|t| t.id == tone_id)
        .unwrap_or(&IM_TONE_TEMPLATES[0]);

    let mut sys = tpl.system_prompt.to_string();
    let extra = custom_instruction.trim();
    if !extra.is_empty() {
        sys.push_str("\n\n【用户补充偏好】\n");
        sys.push_str(extra);
    }

    let ctx = json!({
        "imApp": if app_name.is_empty() { "微信/IM" } else { app_name },
        "recipientHint": recipient_hint.trim(),
        "draftMessage": draft
    });
    let evidence = serde_json::to_string_pretty(&ctx)
        .unwrap_or_else(|_| format!("{{\"draftMessage\":{:?}}}", draft));
    let usr = format!("{}{}", tpl.user_prefix, evidence);
    (sys, usr)
}

pub fn build_direct_prompt_pair(template_id: &str, draft: &str, custom_instruction: &str) -> (String, String) {
    let mapped_id = match template_id {
        "user-prompt-planning" | "context-user-prompt-planning" => "wb-step-plan",
        "context-user-prompt-professional" => "user-prompt-professional",
        "context-user-prompt-basic" => "user-prompt-basic",
        other => other,
    };
    let tpl = SPARKIN_TEMPLATES
        .iter()
        .find(|t| t.id == mapped_id)
        .unwrap_or(&SPARKIN_TEMPLATES[0]);

    let mut sys = tpl.system_prompt.to_string();
    let extra = custom_instruction.trim();
    if !extra.is_empty() {
        sys.push_str("\n\n【用户全局偏好约束（改写时必须遵循）】\n");
        sys.push_str(extra);
    }

    let evidence = serde_json::to_string_pretty(&json!({ "originalPrompt": draft }))
        .unwrap_or_else(|_| format!("{{\"originalPrompt\":{:?}}}", draft));
    let usr = format!("{}{}", tpl.user_prefix, evidence);
    (sys, usr)
}

pub fn build_mcp_template_payload(tpl: &BuiltinTemplateDef) -> Value {
    let user_mustache = format!(
        "{}{{\n  \"originalPrompt\": {{{{#helpers.toJson}}}}{{{{{{originalPrompt}}}}}}{{{{/helpers.toJson}}}}\n}}",
        tpl.user_prefix
    );
    json!({
        "id": tpl.id,
        "name": tpl.name,
        "content": [
            { "role": "system", "content": tpl.system_prompt },
            { "role": "user", "content": user_mustache }
        ],
        "metadata": {
            "version": "1.0.0",
            "lastModified": 1735000000000u64,
            "author": "SparkIn",
            "description": tpl.description,
            "templateType": "userOptimize",
            "language": "zh"
        },
        "isBuiltin": false
    })
}

pub fn clean_and_validate_output(raw: &str) -> Result<String, String> {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return Err("模型返回内容为空".into());
    }

    // Strip reasoning <think>...</think> blocks emitted by hybrid reasoning models
    while let Some(start) = s.find("<think>") {
        if let Some(end_rel) = s[start..].find("</think>") {
            let end_idx = start + end_rel + "</think>".len();
            let mut next = String::with_capacity(s.len());
            next.push_str(&s[..start]);
            next.push_str(&s[end_idx..]);
            s = next.trim().to_string();
        } else {
            break;
        }
    }

    // Strip outer triple-backtick code fence if present
    if s.starts_with("```") && s.ends_with("```") {
        if let Some(first_nl) = s.find('\n') {
            let inner = &s[first_nl + 1..s.len() - 3];
            s = inner.trim().to_string();
        }
    }

    for prefix in &[
        "优化后的提示词如下：",
        "优化后的提示词：",
        "改写后的提示词如下：",
        "改写后的提示词：",
        "润色后的消息如下：",
        "润色后的消息：",
        "优化后的消息：",
        "建议发送：",
        "建议回复：",
        "优化结果：",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
        }
    }

    let refusal_markers = [
        "无法直接生成优化后的",
        "没有实际提供需要优化的",
        "需要你手动复制粘贴",
        "不是待优化内容",
    ];
    if refusal_markers.iter().any(|m| s.contains(m)) {
        return Err("模型误将草稿识别为元对话，已拦截避免污染输入框".into());
    }

    if s.is_empty() {
        return Err("清洗后内容为空".into());
    }
    Ok(s)
}

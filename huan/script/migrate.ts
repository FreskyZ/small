import fs from 'node:fs/promises';
import npfs from 'node:fs';
import path from 'node:path';
import dayjs from 'dayjs';
import { diffLines } from 'diff';
import yaml from 'yaml';

// you need a name to differ from other types, so use True for true source
// UPDATE: although most of them are gone, keep these names because they are used for long time
type TrueContentBlock =
    // active flag is not related to this script
    | { kind: 'text', value: string, name?: string }
    | { kind: 'think', value: string }
    | { kind: 'file', name: string }
    // tool use is not related to this script, just declare a kind
    | { kind: 'tool-use', id: string, name: string, input: string, }
    | { kind: 'tool-result', id: string, value: string }
interface TrueMessage {
    role: 'system' | 'user' | 'assistant',
    id: number,
    parentId: number, // 0 for no parent id
    content: TrueContentBlock[],
    metadata?: Record<string, any>,
    response?: Record<string, any>,
    // request config is not related to this script
}
interface TrueFile {
    id: string,
    name: string,
    metadata: Record<string, any>,
}
interface TrueSession {
    filename: string, // manually include a filename for easy id and navigation
    name: string,
    messages: TrueMessage[],
    metadata: Record<string, any>,
    files: TrueFile[],
}
async function readtrue(baseDirectory: string): Promise<TrueSession[]> {

    const sessions: TrueSession[] = (await Promise.all((await fs.readdir(baseDirectory)).map(async (filename): Promise<TrueSession> => {
        if (!filename.endsWith('.yml')) { return; }
        let session: any;
        try {
            session = yaml.parse(await fs.readFile(path.join(baseDirectory, filename), 'utf-8'));
        } catch (error: any) {
            console.log(filename, error);
        }
        const messages: TrueMessage[] = [];
        for (const key of Object.keys(session)) {
            if (key.startsWith('user ')) {
                messages.push({
                    role: 'user',
                    id: +key.substring(5).split('>')[0],
                    parentId: key.includes('>') ? +key.substring(5).split('>')[1] : 0,
                    ...session[key],
                });
            } else if (key.startsWith('assistant ')) {
                messages.push({
                    role: 'assistant',
                    id: +key.substring(10).split('>')[0],
                    parentId: key.includes('>') ? +key.substring(10).split('>')[1] : 0,
                    ...session[key],
                });
            } else if (key.startsWith('system ')) {
                messages.push({
                    role: 'system',
                    id: +key.substring(7).split('>')[0],
                    parentId: key.includes('>') ? +key.substring(7).split('>')[1] : 0,
                    ...session[key],
                });
            }
        }
        // assign response metadata to metadata to make reading easier
        messages.forEach(m => { if (m.response) { m.metadata = m.response; } });
        return { filename: filename.split('.')[0], name: session.name, messages, metadata: session.metadata, files: session.files };
    }))).filter(x => x);
    for (const session of sessions) {
        // console.log(session.filename, session.name, session.messages.length, JSON.stringify(session.metadata));
        for (const message of session.messages) {
            // don't forget content in truemessage can be string
            if (typeof message.content == 'string') {
                message.content = [{ kind: 'text', value: message.content }];
            }
        }
    }
    return sessions;
}
const truesessions = await readtrue('/data/huan-data');

// although session3, session4, session6, sessionalt1-3 are all gone, keep the naming convention to make it unique
interface Session7 {
    id: string,
    title: string,
    pinned: boolean,
    current_message_id: number,
    inserted_at: string, // iso8601
    updated_at: string, // iso8601
    messages: Message7[],
}
// this is very source4
interface Message7 {
    id: number,
    parent_id?: number,
    role: 'USER' | 'ASSISTANT',
    status: 'FINISHED' | 'CONTENT_FILTER' | 'INCOMPLETE' | 'TIMEOUT',
    thinking_enabled: boolean,
    search_enabled: boolean,
    accumulated_token_usage: number,
    inserted_at: string,
    fragments: Fragment7[],
}
interface File7 {
    id: string,
    file_name: string,
    file_size: number,
    token_usage: number,
    inserted_at: string, // iso8601
    export_path: string,
    is_image: boolean,
    width: number,
    height: number,
}
interface Result7 {
    url: string,
    title: string,
    snippet: string,
    published_at: string, // iso8601
    site_icon: string,
    site_name: string,
}
type Fragment7 =
    | { type: 'REQUEST', content: string }
    | { type: 'THINK', content: string }
    | { type: 'RESPONSE', content: string }
    // special RESPONSE for timeout or content_filter
    | { type: 'TEMPLATE_RESPONSE', content: string }
    | { type: 'FILE', files: File7[] }
    | {
        type: 'TOOL_SEARCH',
        queries: string[],
        results: Result7[],
        status: 'FINISHED' | 'FAILED',
    }
    // no data
    | { type: 'READ_LINK', results: [] }
    | { type: 'CONTENT_RISK', content: string, style: 'WARNING' }

// source 7, deepseek chatapp data migration 202612, from formal export function
// the data structure completely change between 202611 and 202612? the new data structure looks very like source4?
// stage#1: validate session level and message level properties, fix inconsistencies by editing existing data files
// stage#2: remove manifest, session_index, and edit histories
//          validate message level properties, text content blocks and files, fill in missing file level properties
// stage#3: validate search results, fill in missing search tool values
// stage#4: clear edits in read function, complete write function and complete workflow
// workflow:
// 1. run pass read, then run pass write
// 2. disable write and change truesession to use -stage and run pass read
// 3. move -stage files into main data directory and reset truesession directory and run pass read

async function read7(): Promise<Session7[]> {
    const baseDirectory = '/data';

    let matchCount = 0;
    let sessionCount = 0;
    let messageCount = 0;
    let allSessions: Session7[] = [];
    // let newSessionCount = 0;
    await Promise.all((await fs.readdir(path.join(baseDirectory, 'chat_sessions'))).map(async filename => {
        // lazy to regex match guid, use length and file ext should be enough
        if (filename.length != 41 || !filename.endsWith('.json')) { return; }
        const originalContent = await fs.readFile(path.join(baseDirectory, 'chat_sessions', filename), 'utf-8');
        const session = JSON.parse(originalContent) as Session7;
        allSessions.push(session);
        const filenameWithoutExtension = filename.substring(0, 36);
        
        sessionCount += 1;
        // RESULT: ok
        if (!session.id) {
            console.log(`${filename}: missing session id`);
        }
        // RESULT: ok
        if (filenameWithoutExtension != session.id) {
            console.log(`${filename}: session id not same as file name`);
        } else { matchCount += 1; }
        // RESULT: no unexpected data structure
        const actualProperties = Object.keys(session).sort((a, b) => a.localeCompare(b));
        const expectProperties = ['id', 'title', 'pinned', 'inserted_at', 'updated_at', 'current_message_id', 'messages'].sort((a, b) => a.localeCompare(b));
        if (actualProperties.length != expectProperties.length || actualProperties.some((n, i) => expectProperties[i] != n)) {
            console.log(`${session.id} property name mismatch ${actualProperties}`);
        } else { matchCount += 1; }

        const truesession = truesessions.find(s => s.metadata?.source?.startsWith('deepseek-chatapp-migration-') && s.metadata['source-id'] == session.id);
        if (!truesession) {
            // newSessionCount += 1;
            // console.log(`${session.id} is new`);
        }
        const header = `${truesession? `${truesession.filename}/` : ''}${filenameWithoutExtension}`;

        // RESULT: classic 1 content filtered session
        if (typeof session.title != 'string' || !session.title) {
            console.log(`${header}: missing title`);
        } else { matchCount += 1; }
        // RESULT: ok, don't forget trim
        if (truesession && session.title && session.title.trim() != truesession.name) {
            console.log(`${header}: title mismatch`);
        } else { matchCount += 1; }

        // RESULT: none
        if (session.pinned) {
            console.log(`${header} is pinned`);
        } else { matchCount += 1; }

        // RESULT: ok
        if (truesession && !dayjs(session.inserted_at).isSame(dayjs(truesession.metadata['source-create-time']), 'second')) {
            console.log(`${header} create time mismatch`);
        } else { matchCount += 1; }
        // RESULT: ok
        if (truesession && session.inserted_at != session.updated_at
            && !dayjs(session.updated_at).isSame(dayjs(truesession.metadata['source-update-time']), 'second')
        ) {
            console.log(`${header} update time mismatch`);
        } else { matchCount += 1; }

        // only source 4 have this field, UPDATE: fixed for source 5 sessions
        // RESULT: ok
        if (truesession && session.current_message_id
            // && truesession.metadata.source == 'deepseek-extract-2025'
            && session.current_message_id != truesession.metadata['source-current-message-id']
        ) {
            console.log(`${header} current-message-id mismatch`, session.current_message_id, truesession.metadata['source-current-message-id']);
        } else { matchCount += 1; }
        // 我超 nodejs yaml 甚至可以给超长内容换行，你官方libyaml写的什么玩意儿
        // const newContent = document.toString({ indentSeq: false, lineWidth: 0 });

        // RESULT: ok, no message count change for existing sessions
        if (truesession && session.messages.length != truesession.messages.length) {
            console.log(`${header}: message count mismatch`);
        } else { matchCount += 1; }

        for (const message of session.messages) {
            messageCount += 1;
            // RESULT: ok
            if (!message.id) {
                console.log(`${header} missing message id`)
            } else { matchCount += 1; }
            const mheader = `${header}/message#${message.id}`;

            // RESULT: no unexpected data structure
            const actualProperties = Object.keys(message).filter(k => k != 'parent_id').sort((a, b) => a.localeCompare(b));
            const expectProperties = ['id', 'role', 'status', 'thinking_enabled',
                'search_enabled', 'accumulated_token_usage', 'inserted_at', 'fragments'].sort((a, b) => a.localeCompare(b));
            if (actualProperties.length != expectProperties.length || actualProperties.some((n, i) => expectProperties[i] != n)) {
                console.log(`${mheader} property name mismatch ${actualProperties}`);
            } else { matchCount += 1; }

            const truemessage = truesession ? truesession.messages.find(m => m.id == message.id) : null;
            // RESULT: all found
            if (truesession && !truemessage) {
                console.log(`${mheader} not found in truesession`);
            } else { matchCount += 1; }

            const parentMessage = session.messages.find(m => m.id == message.parent_id);
            // RESULT: ok
            if (message.parent_id && !parentMessage) {
                console.log(`${mheader} parent id not found`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (truemessage && message.parent_id && message.parent_id != truemessage.parentId) {
                console.log(`${mheader} parent id mismatch`, message.parent_id, truemessage.parentId);
            } else { matchCount += 1; }

            // RESULT: ok
            if (!['USER', 'ASSISTANT'].includes(message.role)) {
                console.log(`${mheader} unexpected role`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (truemessage && message.role.toLowerCase() != truemessage.role) {
                console.log(`${mheader} role mismatch`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (parentMessage && !((message.role == 'USER'
                && parentMessage.role == 'ASSISTANT') || (message.role == 'ASSISTANT' || parentMessage.role == 'USER'))
            ) {
                console.log(`${mheader} unexpected parent role relationship`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (!message.parent_id && message.role == 'ASSISTANT') {
                console.log(`${mheader} assistant message must have parent id`);
            } else { matchCount += 1; }

            // RESULT: ok
            if (truemessage && !dayjs(message.inserted_at).isSame(dayjs(truemessage.metadata['create-time']), 'second')) {
                console.log(`${mheader} create time mismatch`);
            } else { matchCount += 1; }

            // RESULT: ok
            // incomplete is user cancel, timeout is server busy I guess
            if (!['FINISHED', 'CONTENT_FILTER', 'INCOMPLETE', 'TIMEOUT'].includes(message.status)) {
                console.log(`${mheader} unexpected status`, message.status);
            } else { matchCount += 1; }
            // RESULT: incomplete may not mean no fragments
            if (message.status == 'INCOMPLETE' && message.fragments.length) {
                // console.log(`${mheader} is incomplete but content is not empty`, message.fragments);
            }
            // RESULT: no fragments means incomplete status
            if (!message.fragments.length && message.status != 'INCOMPLETE') {
                console.log(`${mheader} no fragments but not incomplete`);
            }
            // RESULT: all match
            // by the way, at 20250413 deepseek chatapp timeout for last time, and never timeout like this anymore
            if (message.status == 'TIMEOUT' && ![
                '服务器繁忙，请稍后再试。',
                'The server is busy. Please try again later.'
            ].includes((message.fragments[0] as any).content)) {
                console.log(`${mheader} is timeout but content not look like timeout`, message.fragments);
            } else { matchCount += 1; }
            // RESULT: many timeout sessions was marked FINISHED in source 4, and fixed, now none
            if (truesession && message.status != truemessage.metadata.status) {
                console.log(`${mheader} status mismatch`, message.status, truemessage.metadata.status);
            } else { matchCount += 1; }

            // RESULT: ok
            if (typeof message.thinking_enabled != 'boolean' || typeof message.search_enabled != 'boolean') {
                console.log(`${mheader} thinking enabled or search enabled is not boolean`);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.thinking_enabled && !truemessage.metadata['thinking-enabled']) {
                console.log(`${mheader} thinking enabled mismatch`);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.search_enabled && !truemessage.metadata['search-enabled']) {
                console.log(`${mheader} search enabled mismatch`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (typeof message.accumulated_token_usage != 'number') {
                console.log(`${mheader} accumualated token usage is not number`);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.accumulated_token_usage && message.accumulated_token_usage != truemessage.metadata['accumulated-token-usage']) {
                console.log(`${mheader} accumulated token usage mismatch`, message.accumulated_token_usage, truemessage.metadata['accumulated-token-usage']);
            } else { matchCount += 1; }

            for (const [fragment, fragmentIndex] of message.fragments.map((f, i) => [f, i] as const)) {
                const anyfragment = fragment as any;
                const fheader = `${mheader}/fragment#${fragmentIndex}`;
                // RESULT: ok
                if (message.role == 'USER' && !['REQUEST', 'FILE'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type for user`, fragment.type);
                } else if (message.role == 'ASSISTANT' && !['RESPONSE', 'TEMPLATE_RESPONSE', 'THINK', 'TOOL_SEARCH', 'READ_LINK', 'CONTENT_RISK'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type for assistant`, fragment.type);
                } else { matchCount += 1; }

                // text blocks are all simple { content: string }
                if (['REQUEST', 'THINK', 'RESPONSE', 'TEMPLATE_RESPONSE'].includes(fragment.type)) {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'content') {
                        console.log(`${fheader}: ${fragment.type} unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (typeof anyfragment.content != 'string' || !anyfragment.content) {
                        console.log(`${fheader}: ${fragment.type} content is not string or is empty`);
                    } else { matchCount += 1; }
                }

                if (fragment.type == 'REQUEST') {
                    // RESULT: none
                    if (message.fragments.filter(f => f.type == 'REQUEST').length != 1) {
                        console.log(`${fheader} multiple REQUEST blocks?`);
                    }
                    if (truemessage) {
                        const trueContent = typeof truemessage.content == 'string'
                            ? truemessage.content : (truemessage.content.find(c => c.kind == 'text') as any).value;
                        // RESULT: ok
                        if (fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n') != trueContent) {
                            console.log(`${fheader}: REQUEST content mismatch`);
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'THINK') {
                    // RESULT: none
                    if (message.fragments.filter(f => f.type == 'THINK').length != 1) {
                        console.log(`${fheader} multiple THINK blocks?`);
                    }
                    // RESULT: new export format don't have citation syntax, some thinking block have citation syntax
                    if (truemessage) {
                        const oldContent = (truemessage.content[0] as any).value as string;
                        const newContent = fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                        if (newContent != oldContent) {
                            // console.log(`${fheader}: THINK content mismatch`, newContent, oldContent);
                            const oldContentWithoutCitation = oldContent
                                .replaceAll(/\[!?citation:\d+\]/g, '')
                                // don't forget to trim again after remove citation syntax
                                .trim().split('\n').map(v => v.trimEnd()).join('\n');
                            // RESULT: all same, what are you actually saving in your database?
                            if (oldContentWithoutCitation != newContent) {
                                console.log(`${fheader}: THINK content still mismatch`,
                                    diffLines(newContent, oldContentWithoutCitation).filter(c => c.added || c.removed));
                            } else { matchCount += 1; }
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'RESPONSE') {
                    // RESULT: none
                    if (message.fragments.filter(f => f.type == 'RESPONSE').length != 1) {
                        console.log(`${fheader} multiple RESPONSE blocks?`);
                    }
                    // assistant message will not use plain content if you forget
                    // RESULT: new export format don't have citation syntax
                    if (truemessage) {
                        // may have think block if you forget
                        const blockIndex = message.fragments.some(f => f.type == 'THINK') ? 1 : 0;
                        const oldContent = (truemessage.content[blockIndex] as any).value as string;
                        const newContent = fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                        if (newContent != oldContent) {
                            // console.log(`${fheader}: RESPONSE content mismatch`, newContent, oldContent);
                            const oldContentWithoutCitation = oldContent
                                .replaceAll(/\[!?citation:\d+\]/g, '')
                                .trim().split('\n').map(v => v.trimEnd()).join('\n');
                            // RESULT: all same, what are you actually saving in your database?
                            if (oldContentWithoutCitation != newContent) {
                                console.log(`${fheader} RESPONSE content still mismatch`,
                                    diffLines(newContent, oldContentWithoutCitation).filter(c => c.added || c.removed));
                            } else { matchCount += 1; }
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'TEMPLATE_RESPONSE') {
                    // RESULT: none
                    if (message.fragments.filter(f => f.type == 'TEMPLATE_RESPONSE').length != 1) {
                        console.log(`${fheader} multiple TEMPLATE_RESPONSE blocks?`);
                    }
                    // RESULT: none
                    if (message.status != 'TIMEOUT' && message.status != 'CONTENT_FILTER') {
                        console.log(`${fheader} TEMPLATE_RESPONSE but is not TIMEOUT or CONTENT_FILTER`, fragment);
                    }
                    // RESULT: same
                    if (truemessage && fragment.content != (truemessage.content[0] as any).value) {
                        console.log(`${fheader} TEMPLATE_RESPONSE unexpected content`);
                    } else { matchCount += 1; }
                    // RESULT: none
                    if (message.fragments.some(f => f.type == 'RESPONSE')) {
                        console.log(`${fheader} TEMPLATE_RESPONSE and RESPONSE appear at the same time`);
                    } else { matchCount += 1; }
                
                } else if (fragment.type == 'READ_LINK') {
                    // no data for this, I guess this is web fetch tool
                    // these have urls in user message, seems new feature after 202603
                    // but I did not send these urls to read, and many of them are example.com
                    // console.log(fheader, fragment);
                    if (fragment.results.length) {
                        console.log(fheader, fragment);
                    }
                } else if (fragment.type == 'CONTENT_RISK') {
                    // RESULT: none
                    if (message.fragments.filter(f => f.type == 'CONTENT_RISK').length != 1) {
                        console.log(`${fheader} multiple CONTENT_RISK blocks?`);
                    }
                    // RESULT: no unexpected structure
                    const properties = Object.keys(fragment).filter(k => k != 'type').sort((a, b) => a.localeCompare(b));
                    if (properties.length != 2 || properties[0] != 'content' || properties[1] != 'style') {
                        console.log(`${fheader}: CONTENT_RISK unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: all this value
                    if (fragment.style != 'WARNING') {
                        console.log(`${fheader}: CONTENT_RISK unexpected style`, fragment.style);
                    } else { matchCount += 1; }
                    // RESULT: only these values
                    if (![
                        'This response is AI-generated, for reference only.',
                        'This response may contain legal advice. AI-generated content, for reference only. Please consult a professional lawyer.',
                    ].includes(fragment.content)) {
                        console.log(`${fheader}: CONTENT_RISK unexpected content`, fragment.content);
                    } else { matchCount += 1; }
                    // RESULT: ok after edit
                    if (truemessage && fragment.content != truemessage.metadata['content-risk']) {
                        console.log(`${fheader}: CONTENT_RISK mismatch`);
                    } else { matchCount += 1; }

                } else if (fragment.type == 'FILE') {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'files') {
                        console.log(`${fheader}: FILE unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (!Array.isArray(fragment.files) || !fragment.files.length) {
                        console.log(`${fheader}: FILE files is not array or is empty`);
                    } else { matchCount += 1; }

                    for (const [file, fileIndex] of fragment.files.map((f, i) => [f, i] as const)) {
                        // RESULT: no unexpected structure, no optional properties
                        const actualProperties = Object.keys(file).sort((a, b) => a.localeCompare(b));
                        const expectProperties = ['id', 'file_name', 'file_size', 'token_usage',
                            'inserted_at', 'export_path', 'is_image', 'width', 'height'].sort((a, b) => a.localeCompare(b));
                        if (actualProperties.length != expectProperties.length || actualProperties.some((n, i) => expectProperties[i] != n)) {
                            console.log(`${fheader}/file#${fileIndex}: property name mismatch ${actualProperties}`);
                        } else { matchCount += 1; }

                        // RESULT: ok
                        if (typeof file.id != 'string' || !file.id) {
                            console.log(`${fheader}/file#${fileIndex}: id is not string or is empty`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (typeof file.file_name != 'string' || !file.file_name) {
                            console.log(`${fheader}/file#${fileIndex}: file name is not string or is empty`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (typeof file.file_size != 'number' || !file.file_size) {
                            console.log(`${fheader}/file#${fileIndex}: file size is not number or is 0`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (typeof file.token_usage != 'number' || !file.token_usage) {
                            console.log(`${fheader}/file#${fileIndex}: token usage is not number or is 0`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (typeof file.inserted_at != 'string' || !file.inserted_at) {
                            console.log(`${fheader}/file#${fileIndex}: create time is not string or is empty`);
                        } else { matchCount += 1; }

                        // export_path is the path in chat_sessions/{sessionid}_files/{fileid}_{filename}
                        if (file.export_path) {
                            // console.log(`${fheader}/file#${fileIndex}: has export path`, file);
                        }
                        // RESULT: ok
                        if (file.export_path && typeof file.export_path != 'string') {
                            console.log(`${fheader}/file#${fileIndex}: export path is not string`);
                        } else { matchCount += 1; }
                        // RESULT: ok, redundent data
                        if (file.export_path && file.export_path != `chat_sessions/${session.id}_files/${file.id}_${file.file_name}`) {
                            console.log(`${fheader}/file#${fileIndex}: unexpected export path`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (file.export_path && !npfs.existsSync(`/data/${file.export_path}`)) {
                            console.log(`${fheader}/file#${fileIndex}: export path not exist`);
                        } else { matchCount += 1; }
                        
                        if (typeof file.is_image != 'boolean') {
                            console.log(`${fheader}/file#${fileIndex}: is image is not boolean`);
                        } else { matchCount += 1; }
                        // RESULT: match, exactly all images are exported
                        // others are all text files and can be seen on official web app
                        // but will not download them automatically because nowadays official web app have very strong defense
                        if (!!file.export_path != !!file.is_image) {
                            console.log(`${fheader}/file#${fileIndex}: has export path not same as is image`);
                        } else { matchCount += 1; }

                        // RESULT: ok
                        if (file.width && typeof file.width != 'number') {
                            console.log(`${fheader}/file#${fileIndex}: width is not number`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if (file.height && typeof file.height != 'number') {
                            console.log(`${fheader}/file#${fileIndex}: height is not number`);
                        } else { matchCount += 1; }
                        // RESULT: ok
                        if ((file.width || file.height) && !file.is_image) {
                            console.log(`${fheader}/file#${fileIndex}: width or height without image?`);
                        } else { matchCount += 1; }
                        // RESULT: some
                        if (file.is_image && (!file.width || !file.height)) {
                            // console.log(`${fheader}/file#${fileIndex}: image widthout width or height`);
                        }

                        // although non image files not exported, but file information is all exported and need validation
                        if (truemessage) {
                            // RESULT: ok
                            const truefileblock = truemessage.content.find(f => f.kind == 'file' && f.name == file.file_name);
                            if (!truefileblock) {
                                console.log(`${fheader}/file#${fileIndex}: file block not found`);
                            } else { matchCount += 1; }
                            // RESULT: all found
                            const truefile = truesession.files.find(f => f.name == (truefileblock as any).name);
                            if (!truefile) {
                                console.log(`${fheader}/file#${fileIndex}: true file not found`);
                            } else { matchCount += 1; }
                            // console.log(file, truefileblock, truefile);

                            // RESULT: ok
                            if (file.id != truefile.metadata['source-id']) {
                                console.log(`${fheader}/file#${fileIndex}: id mismatch`, file.id, truefile.metadata['source-id']);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (file.file_name != truefile.name) {
                                console.log(`${fheader}/file#${fileIndex}: file name mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (file.file_size != truefile.metadata['size']) {
                                console.log(`${fheader}/file#${fileIndex}: file size mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (file.token_usage != truefile.metadata['token-usage']) {
                                console.log(`${fheader}/file#${fileIndex}: token usage mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            // the second condition is that 202612 data is not same as 202507 data,
                            // while 202507 data's old session's file's create time is same day as session create time, about 202503,
                            // but 202612 data's old session's file's create time is a later 202512, I think that's the time they migrate to formal files api
                            // I recorded both for fun so can check here
                            if (file.inserted_at != truefile.metadata['create-time'] && file.inserted_at != truefile.metadata['source-migrate-time']) {
                                console.log(`${fheader}/file#${fileIndex}: create time mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (file.width && file.height && (truefile.metadata['dimension'][0] != file.width || truefile.metadata['dimension'][1] != file.height)) {
                                console.log(`${fheader}/file#${fileIndex}: dimensions mismatch`);
                            } else { matchCount += 1; }
                        }
                    }
                } else if (fragment.type == 'TOOL_SEARCH') {
                    // RESULT: no unexpected structure
                    const properties = Object.keys(fragment).filter(k => k != 'type').sort((a, b) => a.localeCompare(b));
                    if (properties.length != 3 || properties[0] != 'queries' || properties[1] != 'results' || properties[2] != 'status') {
                        console.log(`${fheader}: TOOL_SEARCH unexpected structure`, properties);
                    } else { matchCount += 1; }

                    // RESULT: all not empty
                    if (!Array.isArray(fragment.queries) || !fragment.queries) {
                        console.log(`${fheader}: TOOL_SEARCH queries is not array or is empty`);
                    } else { matchCount += 1; }
                    // RESULT: all not empty
                    if (!Array.isArray(fragment.results) || !fragment.results) {
                        console.log(`${fheader}: TOOL_SEARCH results is not array or is empty`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (!['FINISHED', 'FAILED'].includes(fragment.status)) {
                        console.log(`${fheader}: TOOL_SEARCH unexpected status`);
                    } else { matchCount += 1; }
                    // RESULT: 1 case content filtered
                    // if (fragment.status == 'FAILED') { console.log(fragment); }

                    // RESULT: 1 session
                    // manually change that to tool calls and skip validation
                    // which result in a message count mismatch and parent id mismatch, which is acceptable
                    if (message.fragments.filter(f => f.type == 'TOOL_SEARCH').length != 1) {
                        // console.log(`${fheader} multiple TOOL_SEARCH blocks`);
                        continue;
                    }

                    for (const query of fragment.queries) {
                        // RESULT: all non empty
                        if (typeof query != 'string' || !query) {
                            console.log(`${fheader}: TOOL_SEARCH query element is not string`);
                        } else { matchCount += 1; }
                    }
                    if (truemessage) {
                        // RESULT: ok
                        if (!truemessage.metadata['search-queries']) {
                            console.log(`${fheader}: TOOL_SEARCH queries mismatch`);
                        } else { matchCount += 1; }
                        if (fragment.queries.length != truemessage.metadata['search-queries'].length
                            || fragment.queries.some((n, i) => truemessage.metadata['search-queries'][i] != n)
                        ) {
                            console.log(`${fheader}: TOOL_SEARCH queries element mismatch`, fragment.queries, truemessage.metadata['search-queries']);
                        } else { matchCount += 1; }
                    }

                    for (const [result, resultIndex] of fragment.results.map((r, i) => [r, i] as const)) {
                        // RESULT: no unexpected structure, no optional properties
                        const actualProperties = Object.keys(result).sort((a, b) => a.localeCompare(b));
                        const expectProperties = ['url', 'title', 'snippet', 'published_at', 'site_icon', 'site_name'].sort((a, b) => a.localeCompare(b));
                        if (actualProperties.length != expectProperties.length || actualProperties.some((n, i) => expectProperties[i] != n)) {
                            console.log(`${fheader}/result#${resultIndex}: property name mismatch ${actualProperties}`);
                        } else { matchCount += 1; }

                        // all of them are string, means this
                        for (const [key, value] of Object.entries(result)) {
                            // these are required and not empty
                            if (['url', 'snippet', 'site_icon'].includes(key)) {
                                // RESULT: ok
                                if (typeof value != 'string' || !value) {
                                    console.log(`${fheader}/result#${resultIndex}: ${key} is not string or is empty`);
                                } else { matchCount += 1; }
                            // these are optional, why is title optional?
                            } else if (['title', 'published_at', 'site_name'].includes(key)) {
                                // RESULT: ok
                                if (value && typeof value != 'string') {
                                    console.log(`${fheader}/result#${resultIndex}: ${key} is not string`);
                                } else { matchCount += 1; }
                            }
                        }
                        // all of them are empty title with meaningful snippet
                        // if (!result.title) { console.log(result); }

                        if (truemessage) {
                            // RESULT: ok
                            if (!truemessage.metadata['search-results']) {
                                console.log(`${fheader}/result#${resultIndex}: results mismatch`);
                            } else { matchCount += 1; }

                            // url seems the only property suitable for identifier
                            // RESULT: all found
                            const trueresult = truemessage.metadata['search-results'].find((r: any) => r.url == result.url);
                            if (!trueresult) {
                                console.log(`${fheader}/result#${resultIndex}: result url not found`);
                            } else { matchCount += 1; }

                            // RESULT: ok
                            if (result.title && result.title.trim() != trueresult.title) {
                                console.log(`${fheader}/result#${resultIndex}: title mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (result.snippet.trim().split('\n').map(v => v.trimEnd()).join('\n') != trueresult.snippet) {
                                console.log(`${fheader}/result#${resultIndex}: snippet mismatch`);
                            } else { matchCount += 1; }
                            // other properties are not important
                        }
                    }
                }
            }
        }
    }));
    console.log(matchCount, sessionCount, messageCount);
    return allSessions;
}
async function write7(sessions: Session7[]) {

    let sessionCount = 0;
    let messageCount = 0;
    for (const session of sessions) {
        if (truesessions.some(s => s.metadata?.source
            ?.startsWith('deepseek-chatapp-migration-') && s.metadata['source-id'] == session.id)
        ) { continue; }
        sessionCount += 1;

        const filename = dayjs(session.inserted_at).format('YYYYMMDD-HHmmss');
        if (npfs.existsSync(`/data/huan-data/${filename}.yml`)) {
            throw new Error(`${filename}/${session.id}: how does this happen?`);
        }
        if (session.messages.some(m => m.fragments.filter(f => f.type == 'TOOL_SEARCH').length > 1)) {
            throw new Error(`${filename}/${session.id}: cannot handle multiple TOOL_RESULT for now`);
        }

        let b = '';
        // oh, title can have colon
        if (!session.title) {
            b += `name: (no title)\n`;
        } else if (session.title.includes(': ')) {
            b += `name: '${session.title.trim()}'\n`;
        } else {
            b += `name: ${session.title.trim()}\n`;
        }
        b += `metadata:\n`;
        b += `  source: deepseek-chatapp-migration-202612\n`;
        b += `  source-id: ${session.id}\n`;
        b += `  source-current-message-id: ${session.current_message_id}\n`;
        b += `  source-create-time: ${dayjs(session.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
        if (session.inserted_at != session.updated_at) {
            b += `  source-update-time: ${dayjs(session.updated_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
        }

        for (const message of session.messages) {
            messageCount += 1;
            b += '\n';
            b += `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}:\n`;
            b += `  content:`;
            if (message.fragments.length == 1 && message.fragments[0].type == 'REQUEST') {
                // you recognize this time?
                const content = message.fragments[0].content;
                if (content.trim().includes('\n')
                    || content.trim().includes(': ')
                    || content.trim().startsWith('"')
                    || content.trim().startsWith('- ')
                ) {
                    b += ` |-\n`;
                    for (const line of content.trim().split('\n')) {
                        if (line.trim().length == 0) {
                            b += '\n'
                        } else {
                            b += `    ${line.trimEnd()}\n`;
                        }
                    }
                } else if (
                    content.trim().includes(' #')
                    // message.content.trim().startsWith('"')
                    // || message.content.trim().startsWith('[')
                    // || /^\d+(\.\d+)?$/.test(message.content.trim())
                ) {
                    b += ` '${content.trim()}'\n`;
                // } else if (message.content.trim().length == 0) {
                //     b += `  content: ''\n`;
                } else {
                    b += ` ${content.trim()}\n`;
                }
            } else {
                b += '\n';

                // files before text blocks
                const filesFragment = message.fragments.find(f => f.type == 'FILE');
                if (filesFragment) {
                    for (const file of filesFragment.files) {
                        b += `  - kind: file\n`;
                        b += `    name: ${file.file_name}\n`;
                        if (file.export_path) {
                            const ext = path.extname(file.file_name);
                            await fs.copyFile(`/data/${file.export_path}`, `/data/huan-data-stage/${filename}-${file.id.substring(0, 4)}${ext}`);
                        }
                    }
                }
                // these 4 text blocks use same formatting
                // in theory thinking should be first, but there is no such requirement in the main program,
                // so rely on exported data have thinking block placed before normal text block
                for (const fragment of message.fragments) {
                    if (fragment.type != 'REQUEST' && fragment.type != 'RESPONSE'
                        && fragment.type != 'THINK' && fragment.type != 'TEMPLATE_RESPONSE')
                    { continue; }
                    b += `  - kind: ${fragment.type == 'THINK' ? 'think' : 'text'}\n`;
                    b += `    value: |-\n`;
                    for (const line of fragment.content.trim().split('\n')) {
                        if (line.trim().length == 0) {
                            b += '\n'
                        } else {
                            b += `      ${line.trimEnd()}\n`;
                        }
                    }
                }
            }
            b += `  ${message.role == 'USER' ? 'metadata' : 'response'}:\n`;

            b += `    status: ${message.status}\n`;
            b += `    create-time: ${dayjs(message.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
            if (message.thinking_enabled) { b += `    thinking-enabled: true\n`; }
            if (message.accumulated_token_usage) { b += `    accumulated-token-usage: ${message.accumulated_token_usage}\n`; }

            const contentRiskFragment = message.fragments.find(f => f.type == 'CONTENT_RISK');
            if (contentRiskFragment) {
                b += `    content-risk: ${contentRiskFragment.content}\n`;
            }

            if (message.search_enabled) { b += `    search-enabled: true\n`; }
            const resultsFragment = message.fragments.find(f => f.type == 'TOOL_SEARCH');
            if (resultsFragment) {
                b += `    search-queries:\n`;
                for (const query of resultsFragment.queries) {
                    b += `    - ${query}\n`;
                }
                b += `    search-results:\n`;
                for (const result of resultsFragment.results) {
                    b += `    - url: ${result.url}\n`;
                    if (result.title.trim().startsWith('[')
                        || result.title.trim().includes(': ')
                        || result.title.trim().includes(' #')
                        || result.title.trim().startsWith('#')
                        || result.title.trim().startsWith('@')
                        || result.title.trim().startsWith('*')
                        || result.title.trim().startsWith("'")
                        || result.title.trim().endsWith(':')
                        || result.title.trim().startsWith('"')
                    ) {
                        if (result.title.trim().includes("'")) {
                            b += `      title: "${result.title.trim()}"\n`;
                        } else {
                            b += `      title: '${result.title.trim()}'\n`;
                        }
                    } else if (!result.title.trim()) {
                        b += `      title: (empty)\n`;
                    } else {
                        b += `      title: ${result.title.trim()}\n`;
                    }
                    if (result.snippet.trim().includes('\n')
                        || result.snippet.trim().startsWith('#')
                        || result.snippet.trim().startsWith('@')
                        || result.snippet.trim().startsWith('[')
                        || result.snippet.trim().startsWith('|')
                        || result.snippet.trim().startsWith('- ')
                        || result.snippet.trim().includes(': ')
                        || result.snippet.trim().endsWith(':')
                        || result.snippet.trim().includes(' #')
                    ) {
                        if (result.snippet.trim().includes('\n')
                            || result.snippet.includes('"') && result.snippet.includes("'")
                        ) {
                            b += `      snippet: |-\n`;
                            for (const line of result.snippet.trim().split('\n')) {
                                if (line.trim().length == 0) {
                                    b += '\n'
                                } else {
                                    b += `        ${line.trimEnd()}\n`;
                                }
                            }
                        } else if (result.snippet.includes("'")) {
                            b += `      snippet: "${result.snippet.trim()}"\n`;
                        } else {
                            b += `      snippet: '${result.snippet.trim()}'\n`;
                        }
                    } else {
                        b += `      snippet: ${result.snippet.trim()}\n`;
                    }
                    if (result.published_at) {
                        b += `      publish-time: ${result.published_at}\n`;
                    }
                    // site_name ?? '(empty)' and site_name || '(empty)' differs for empty string
                    b += `      site-name: ${result.site_name || '(empty)'}\n`;
                    b += `      site-icon: ${result.site_icon}\n`;
                }
            }
        }

        const files = session.messages
            .map(m => m.fragments.filter(f => f.type == 'FILE').map<File7[]>((f: any) => f.files))
            .flat().flat()
            .filter((f, i, a) => a.findIndex(e => e.id == f.id) == i);
        if (files.length) {
            b += `\nfiles:\n`;
        }
        for (const file of files) {
            // console.log(file);
            b += `- id: '${file.id.substring(0, 4)}'\n`;
            b += `  name: ${file.file_name}\n`;
            b += `  metadata:\n`;
            b += `    source-id: ${file.id}\n`;
            b += `    size: ${file.file_size}\n`;
            b += `    token-usage: ${file.token_usage}\n`;
            b += `    create-time: ${file.inserted_at}\n`;
            if (file.width && file.height) {
                b += `    dimension: [${file.width}, ${file.height}]\n`;
            }
        }

        // console.log(`write ${filename}.yml`);
        // await fs.writeFile(`/data/huan-data-stage/${filename}.yml`, b);
        // oh, because of source 7's reentrant structure, the reverse validation is same as read
        // while you should at least pass parse
        yaml.parse(b);
    }
    console.log(sessionCount, messageCount);
}
const session7s = await read7();
// await write7(session7s);

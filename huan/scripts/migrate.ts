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
async function readtrue(): Promise<TrueSession[]> {

    const sessions: TrueSession[] = (await Promise.all((await fs.readdir('/data/huan-data')).map(async (filename): Promise<TrueSession> => {
        if (!filename.endsWith('.yml')) { return; }
        let session: any;
        try {
            session = yaml.parse(await fs.readFile(`/data/huan-data/${filename}`, 'utf-8'));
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
const truesessions = await readtrue();

async function fix5() {
    interface Session5 {
        id: string,
        mapping: Record<string, Message5AndId>,
    }
    interface Message5AndId {
        id: string,
        parent: string,
        children: string[],
        message: Message5,
    }
    interface Message5 {
        model: string,
    }
    const sessions = JSON.parse(await fs.readFile('/data/deepseek-export-20261105.json', 'utf-8')) as Session5[];

    let matchCount = 0;
    for (const [session, sessionIndex] of sessions.map((s, i) => [s, i] as const)) {

        const actualPropertyNames = Object.keys(session).sort((a, b) => a.localeCompare(b));
        const expectedPropertyNames = ['id', 'title', 'inserted_at', 'updated_at', 'mapping'].sort((a, b) => a.localeCompare(b));
        if (actualPropertyNames.length != expectedPropertyNames.length || actualPropertyNames.some((n, i) => expectedPropertyNames[i] != n)) {
            console.log(`session ${session.id} property name mismatch ${actualPropertyNames}`);
        }

        const truesession = truesessions.find(s => s.metadata?.source?.startsWith('deepseek-chatapp-migration-') && s.metadata['source-id'] == session.id);
        if (!truesession) {
            console.log(`${session.id}: true session not found?`);
        }
        const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
        const document = yaml.parseDocument(originalContent);

        for (const [messageId, messageAndId] of Object.entries(session.mapping)) {
            const actualPropertyNames = Object.keys(messageAndId).sort((a, b) => a.localeCompare(b));
            const expectedPropertyNames = ['id', 'parent', 'children', 'message'].sort((a, b) => a.localeCompare(b));
            if (actualPropertyNames.length != expectedPropertyNames.length || actualPropertyNames.some((n, i) => expectedPropertyNames[i] != n)) {
                console.log(`session ${session.id} message ${messageId} property name mismatch ${actualPropertyNames}`);
            }

            if (messageId == 'root') {
                continue;
            }
            const message = messageAndId.message;
            const truemessage = truesession ? truesession.messages.find(m => m.id == +messageId) : null;
            if (truesession && !truemessage) {
                console.log(`session ${truesession.filename} message ${messageId} not found in existing data`);
            }

            // this is still using -chat and -reasoner? but not -flash and -pro?
            if (!['deepseek-chat', 'deepseek-reasoner'].includes(message.model)) {
                console.log(`session ${session.id} message ${messageId} model ${message.model}`);
            } else { matchCount += 1; }

            const messageKey = `${truemessage.role} ${messageId}${truemessage.parentId ? `>${truemessage.parentId}` : ''}`;
            const metadataKey = truemessage.role == 'user' ? 'metadata' : 'response';
            document.setIn([messageKey, metadataKey, 'model'], message.model);
        }
        const updatedContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
        const changes = diffLines(originalContent, updatedContent).filter(c => c.added || c.removed);
        // console.log(changes);
        // RESULT: ok
        if (changes.some(c => c.removed)) {
            console.log(`${truesession.filename}: some change is removed?`);
        } else { matchCount += 1; }
        // RESULT: ok
        for (const change of changes) {
            if (change.value.trim() != `model: deepseek-chat` && change.value.trim() != 'model: deepseek-reasoner') {
                console.log(`${truesession.filename}: unexpected change?`, change);
            } else { matchCount += 1; }
        }

        // console.log(`write /data/huan-data-stage/${truesession.filename}.yml`);
        // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, updatedContent);
        // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, updatedContent);
    }
    console.log(matchCount);
    return sessions;
}
// await fix5();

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
type Fragment7 =
    | { type: 'REQUEST', content: string }
    | { type: 'THINK', content: string }
    | { type: 'RESPONSE', content: string }
    // special RESPONSE for timeout or content_filter
    | { type: 'TEMPLATE_RESPONSE', content: string }
    | {
        type: 'FILE',
        files: {
            id: string,
            file_name: string,
            file_size: number,
            token_usage: number,
            inserted_at: string, // iso8601
            export_path: string,
            is_image: boolean,
            width: number,
            height: number,
        }[],
    }
    | {
        type: 'TOOL_SEARCH',
        queries: string[],
        results: {
            url: string,
            title: string,
            snippet: string,
            published_at: string, // iso8601
            site_icon: string,
            site_name: string,
        }[],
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
// TODO for stable version, after validate itself properties, message id exist regard as same, message id list same regard as session same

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

        sessionCount += 1;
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
            console.log(`${header}: title mismatch (2)`);
        } else { matchCount += 1; }

        // RESULT: none
        if (session.pinned) {
            console.log(`${header} is pinned`);
        } else { matchCount += 1; }

        // RESULT: ok
        if (truesession && !dayjs(session.inserted_at).isSame(dayjs(truesession.metadata['source-create-time']), 'second')) {
            console.log(`${header} time mismatch (2)`);
        } else { matchCount += 1; }
        // RESULT: ok
        if (truesession && session.inserted_at != session.updated_at
            && !dayjs(session.updated_at).isSame(dayjs(truesession.metadata['source-update-time']), 'second')
        ) {
            console.log(`${header} time mismatch (3)`);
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
            console.log(`${header} session count mismatch (2)`);
        } else { matchCount += 1; }

        let document: ReturnType<typeof yaml.parseDocument>;
        let documentOriginalContent: string;
        if (truesession) {
            documentOriginalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
            document = yaml.parseDocument(documentOriginalContent);
        }
        let hasDocumentChange = false;

        for (const message of session.messages) {
            // RESULT: ok
            if (!message.id) {
                console.log(`${header} missing message id`)
            } else { matchCount += 1; }
            messageCount += 1;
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
            // don't forget validation parent message role relationship for new messages
            // RESULT: ok
            if (parentMessage && !(
                (message.role == 'USER' && parentMessage.role == 'ASSISTANT') || (message.role == 'ASSISTANT' || parentMessage.role == 'USER'))
            ) {
                console.log(`${mheader} unexpected parent role relationship`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (!message.parent_id && message.role == 'ASSISTANT') {
                console.log(`${mheader} assistant message must have parent id`);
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
            if (truemessage && !dayjs(message.inserted_at)
                .isSame(dayjs((truemessage.metadata || truemessage.response)['create-time']), 'second')
            ) {
                console.log(`${mheader} time mismatch`);
            } else { matchCount += 1; }

            // RESULT: ok
            // incomplete is user cancel, timeout is server busy I guess
            if (!['FINISHED', 'CONTENT_FILTER', 'INCOMPLETE', 'TIMEOUT'].includes(message.status)) {
                console.log(`${mheader} unexpected status`, message.status);
            } else { matchCount += 1; }
            // RESULT: incomplete can mean partial, not always mean empty
            if (message.status == 'INCOMPLETE' && message.fragments.length) {
                // console.log(`${mheader} is incomplete but content is not empty`, message.fragments);
            }
            // RESULT: all match, at 20250413 deepseek chatapp timeout for last time, and never timeout like this anymore
            if (message.status == 'TIMEOUT' && ![
                '服务器繁忙，请稍后再试。',
                'The server is busy. Please try again later.'
            ].includes((message.fragments[0] as any).content)) {
                console.log(`${mheader} is timeout but content is not`, message.fragments);
            } else { matchCount += 1; }

            // RESULT: ok
            if (typeof message.thinking_enabled != 'boolean' || typeof message.search_enabled != 'boolean') {
                console.log(`${mheader} thinking enabled or search enabled is not boolean`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (typeof message.accumulated_token_usage != 'number') {
                console.log(`${mheader} accumualated token usage is not number`);
            } else { matchCount += 1; }

            // RESULT: many timeout sessions was marked FINISHED in source 4, and fixed, now none
            if (truesession && message.status != truemessage.metadata.status) {
                console.log(`${mheader} status mismatch`, message.status, truemessage.metadata.status);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.thinking_enabled && !truemessage.metadata['thinking-enabled']) {
                console.log(`${mheader} thinking enabled mismatch`);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.search_enabled && !truemessage.metadata['search-enabled']) {
                console.log(`${mheader} search enabled mismatch`);
            } else { matchCount += 1; }
            // RESULT: none
            if (truesession && message.accumulated_token_usage && message.accumulated_token_usage != truemessage.metadata['accumulated-token-usage']) {
                console.log(`${mheader} accumulated token usage mismatch`);
            } else { matchCount += 1; }

            // RESULT: empty means incomplete, although incomplete don't always mean empty
            if (!message.fragments.length && message.status != 'INCOMPLETE') {
                console.log(`${mheader} no fragments but not incomplete`);
            }

            for (const [fragment, fragmentIndex] of message.fragments.map((f, i) => [f, i] as const)) {
                const fheader = `${mheader}/fragment#${fragmentIndex}`;
                // RESULT: ok
                if (!['REQUEST', 'RESPONSE', 'TEMPLATE_RESPONSE', 'THINK', 'FILE', 'TOOL_SEARCH', 'READ_LINK', 'CONTENT_RISK'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type`, fragment.type);
                }
                // RESULT: ok
                if (message.role == 'USER' && !['REQUEST', 'FILE'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type for user`, fragment.type);
                } else if (message.role == 'ASSISTANT' && !['RESPONSE', 'TEMPLATE_RESPONSE', 'THINK', 'TOOL_SEARCH', 'READ_LINK', 'CONTENT_RISK'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type for assistant`, fragment.type);
                } else { matchCount += 1; }

                if (fragment.type == 'REQUEST') {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'content') {
                        console.log(`${fheader}: REQUEST unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (typeof fragment.content != 'string' || !fragment.content) {
                        console.log(`${fheader}: REQUEST content is not string or is empty`);
                    } else { matchCount += 1; }

                    if (truemessage) {
                        const trueContent = typeof truemessage.content == 'string'
                            ? truemessage.content : (truemessage.content.find(c => c.kind == 'text') as any).value;
                        // RESULT: ok
                        if (fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n') != trueContent) {
                            console.log(`${fheader}: REQUEST content mismatch`);
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'THINK') {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'content') {
                        console.log(`${fheader}: THINK unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (typeof fragment.content != 'string' || !fragment.content) {
                        console.log(`${fheader}: THINK content is not string or is empty`);
                    } else { matchCount += 1; }

                    // RESULT: new export format don't have citation syntax, some thinking block have citation syntax
                    if (truemessage) {
                        const oldContent = (truemessage.content[0] as any).value as string;
                        const newContent = fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                        if (newContent != oldContent) {
                            // console.log(`${fheader}: THINK content mismatch`, fragment.content, (truemessage.content[0] as any).value);
                            // don't forget to trim again after remove citation syntax
                            const oldContentWithout = oldContent
                                .replaceAll(/\[!?citation:\d+\]/g, '')
                                .trim().split('\n').map(v => v.trimEnd()).join('\n');
                            // RESULT: all same, this means no need to change existing data
                            if (oldContentWithout != newContent) {
                                console.log(`${fheader} still not same (2)`, diffLines(newContent, oldContentWithout).filter(c => c.added || c.removed));
                            } else { matchCount += 1; }
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'RESPONSE') {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'content') {
                        console.log(`${fheader}: RESPONSE unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (typeof fragment.content != 'string' || !fragment.content) {
                        console.log(`${fheader}: RESPONSE content is not string or is empty`);
                    } else { matchCount += 1; }

                    // may be think block if you forget
                    const blockIndex = message.fragments.some(f => f.type == 'THINK') ? 1 : 0;
                    // assistant message will not use plain content if you forget
                    // RESULT: new export format don't have citation syntax
                    if (truemessage) {
                        const oldContent = (truemessage.content[blockIndex] as any).value as string;
                        const newContent = fragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                        if (newContent != oldContent) {
                            // console.log(`${fheader}: RESPONSE content mismatch`, fragment.content, (truemessage.content[0] as any).value);
                            const oldContentWithout = oldContent
                                .replaceAll(/\[!?citation:\d+\]/g, '')
                                .trim().split('\n').map(v => v.trimEnd()).join('\n');
                            // RESULT: all same, this means no need to change existing data
                            if (oldContentWithout != newContent) {
                                console.log(`${fheader} still not same`, diffLines(newContent, oldContentWithout).filter(c => c.added || c.removed));
                            } else { matchCount += 1; }
                        } else { matchCount += 1; }
                    }
                } else if (fragment.type == 'TEMPLATE_RESPONSE') {
                    // RESULT: ok
                    if (Object.keys(fragment).length != 2 && Object.keys(fragment).filter(k => k != 'type')[0] != 'content') {
                        console.log(`${fheader}: TEMPLATE_RESPONSE unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: ok
                    if (typeof fragment.content != 'string' || !fragment.content) {
                        console.log(`${fheader}: TEMPLATE_RESPONSE content is not string or is empty`);
                    } else { matchCount += 1; }

                    if (message.status == 'TIMEOUT' || message.status == 'CONTENT_FILTER') {
                        // RESULT: same, this also means TEMPLATE_RESPONSE don't appear with RESPONSE
                        if (fragment.content != (truemessage.content[0] as any).value) {
                            console.log(`${fheader} TEMPLATE_RESPONSE unexpected content`);
                        } else { matchCount += 1; }
                    } else {
                        // RESULT: none
                        console.log(`${fheader} TEMPLATE_RESPONSE but is not TIMEOUT or CONTENT_FILTER`, fragment);
                    }
                    if (message.fragments.some(f => f.type == 'RESPONSE')) {
                        console.log(`${fheader} TEMPLATE_RESPONSE and RESPONSE appear at the same time`);
                    } else { matchCount += 1; }
                
                } else if (fragment.type == 'READ_LINK') {
                    // no data for this, I guess this is web fetch tool
                    // these have urls in user message, seems new feature after 202603
                    // but I did not send these urls to read, and many of them are example.com
                    // console.log(fheader, fragment);

                } else if (fragment.type == 'CONTENT_RISK') {
                    // console.log(fheader, fragment);
                    // RESULT: no unexpected structure
                    const properties = Object.keys(fragment).filter(k => k != 'type').sort((a, b) => a.localeCompare(b));
                    if (properties.length != 2 || properties[0] != 'content' || properties[1] != 'style') {
                        console.log(`${fheader}: CONTENT_RISK unexpected structure`);
                    } else { matchCount += 1; }
                    // RESULT: all same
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
                        // RESULT: ok
                        if (file.export_path && file.export_path != `chat_sessions/${session.id}_files/${file.id}_${file.file_name}`) {
                            console.log(`${fheader}/file#${fileIndex}: unexpected export path`);
                        } else { matchCount += 1; }
                        if (truemessage && file.export_path) {
                            const ext = path.extname(file.file_name);
                            // await fs.copyFile(`/data/${file.export_path}`, `/data/huan-data-stage/${truesession.filename}-${file.id.substring(0, 4)}${ext}`);
                        }

                        // RESULT: ok
                        if (file.export_path && !npfs.existsSync(`/data/${file.export_path}`)) {
                            console.log(`${fheader}/file#${fileIndex}: export path not exist`);
                        } else { matchCount += 1; }
                        
                        if (file.is_image) {
                            // console.log(`${fheader}/file#${fileIndex}: is image`, file);
                        } else {
                            // console.log(file.file_name);
                        }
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
                    // TODO also migrate existing search-results to tool-result in future versions of this migration after server side search is integrated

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

                    for (const query of fragment.queries) {
                        // RESULT: all non empty
                        if (typeof query != 'string' || !query) {
                            console.log(`${fheader}: TOOL_SEARCH query element is not string`);
                        } else { matchCount += 1; }
                    }
                    if (false && truemessage && !truemessage.metadata['search-queries']) {
                        hasDocumentChange = true;
                        const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}`;
                        const metadataKey = message.role == 'USER' ? 'metadata' : 'response';
                        document.setIn([messageKey, metadataKey, 'search-queries'], (fragment as any).queries);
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
                            if (['url', 'snippet', 'site_icon'].includes(key)) {
                                if (typeof value != 'string' || !value) {
                                    console.log(`${fheader}/result#${resultIndex}: ${key} is not string or is empty`);
                                } else { matchCount += 1; }
                            // title is optional?
                            } else if (['title', 'published_at', 'site_name'].includes(key)) {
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

                            // source4 'url', 'title', 'snippet', 'cite-index'?, 'publish-time'?, 'site-name', 'site-icon'
                            // source5 only have url, title
                            // console.log(result, trueresult);
                            // console.log(Object.keys(trueresult).filter(k => k != 'cite-index'));

                            // I mean why do you want to compare every properties that search result other properties are very not important

                            // RESULT: ok
                            if (result.title && result.title.trim() != trueresult.title) {
                                console.log(`${fheader}/result#${resultIndex}: title mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (result.snippet.trim() != trueresult.snippet) {
                                console.log(`${fheader}/result#${resultIndex}: snippet mismatch`);
                            } else { matchCount += 1; }

                            // but not for this time, source5 is missing snippet
                            if (false && !trueresult.snippet) {
                                hasDocumentChange = true;

                                const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}`;
                                const metadataKey = message.role == 'USER' ? 'metadata' : 'response';
                                const searchResultsKey = 'search-results';
                                const searchResultIndex = truemessage.metadata['search-results'].findIndex((r: any) => r.url == result.url);

                                document.setIn([messageKey, metadataKey, searchResultsKey, searchResultIndex, 'snippet'], result.snippet);
                                if (result.published_at) {
                                    document.setIn([messageKey, metadataKey, searchResultsKey, searchResultIndex, 'publish-time'], result.published_at);
                                }
                                if (result.site_name) {
                                    document.setIn([messageKey, metadataKey, searchResultsKey, searchResultIndex, 'site-name'], result.site_name);
                                }
                                if (result.site_icon) {
                                    document.setIn([messageKey, metadataKey, searchResultsKey, searchResultIndex, 'site-icon'], result.site_icon);
                                }
                            }
                        }
                    }
                }
            }
        }
        if (hasDocumentChange) {
            const updatedContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
            const changes = diffLines(documentOriginalContent, updatedContent).filter(c => c.added || c.removed);
            // console.log(changes);
            // RESULT: ok for search results changes
            // RESULT: ok, all add is enough for search-queries change
            if (changes.some(c => c.removed)) {
                console.log(`${header}: some change is removed?`);
            } else { matchCount += 1; }
            // RESULT: ok for search results changes
            // for (const change of changes) {
            //     if (!change.value.trim().startsWith('snippet:')
            //         && !change.value.trim().startsWith('publish-time:')
            //         && !change.value.trim().startsWith('site-name:')
            //         && !change.value.trim().startsWith('site-icon:')
            //     ) {
            //         console.log(`${header}: unexpected change?`, change);
            //     } else { matchCount += 1; }
            // }

            // console.log(`write /data/huan-data-stage/${truesession.filename}.yml`);
            // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, updatedContent);
            // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, updatedContent);
        }
    }));
    console.log(matchCount, sessionCount, messageCount);

    return allSessions;
}
async function write5(sessions: Session7[]) {

    let sessionIndex = 0;
    let reverseValidationSessionCount = 0;
    let reverseValidationMessageCount = 0;
    let reverseValidationContentBlockContent = 0;

    for (const session of sessions) {
        const filename = dayjs(session.inserted_at).format('YYYYMMDD-HHmmss');
        if (filename != '20250708-005909' && npfs.existsSync(`${filename}.yml`)) {
            // console.log(`skip ${filename}`);
            continue;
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
        b += `  source: deepseek-chatapp-migration-202611\n`;
        b += `  source-id: ${session.id}\n`;
        b += `  source-create-time: ${dayjs(session.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
        if (session.inserted_at != session.updated_at) {
            b += `  source-update-time: ${dayjs(session.updated_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
        }
        for (const [messageId, messageAndId] of Object.entries(session.mapping)) {
            if (messageId == 'root') { continue; }
            const message = messageAndId.message;
            const role = message.fragments.some(f => f.type == 'REQUEST' || f.type == 'FILE') ? 'user' : 'assistant';
            b += '\n';
            b += `${role} ${messageId}${messageAndId.parent && messageAndId.parent != 'root' ? `>${messageAndId.parent}` : ''}:\n`;
            if (role == 'assistant') {
                b += `  content:\n`;
                // server side search tool's result is assitant message's content block
                // but for now just record them in metadata
                const thinkingFragment = message.fragments.find(f => f.type == 'THINK');
                if (thinkingFragment) {
                    b += `  - kind: think\n`;
                    b += `    value: |-\n`;
                    for (const line of thinkingFragment.content.trim().split('\n')) {
                        if (line.trim().length == 0) {
                            b += '\n'
                        } else {
                            b += `      ${line.trimEnd()}\n`;
                        }
                    }
                }
                const textFragment = message.fragments.find(f => f.type == 'RESPONSE');
                if (textFragment) {
                    b += `  - kind: text\n`;
                    b += `    value: |-\n`;
                    for (const line of textFragment.content.trim().split('\n')) {
                        if (line.trim().length == 0) {
                            b += '\n'
                        } else {
                            b += `      ${line.trimEnd()}\n`;
                        }
                    }
                }
                if (!thinkingFragment && !textFragment) {
                    b += `  - kind: text\n`;
                    b += `    value: (this is empty message in migrate data, which means 服务器繁忙，请稍后再试)\n`;
                }
                b += '  response:\n';
            } else {
                const textFragment = message.fragments.find(f => f.type == 'REQUEST');
                if (textFragment) {
                    if (textFragment.content.trim().includes('\n')
                        || textFragment.content.trim().includes(': ')
                        || textFragment.content.trim().startsWith('"')
                        || textFragment.content.trim().startsWith('- ')
                    ) {
                        b += `  content: |-\n`;
                        for (const line of textFragment.content.trim().split('\n')) {
                            if (line.trim().length == 0) {
                                b += '\n'
                            } else {
                                b += `    ${line.trimEnd()}\n`;
                            }
                        }
                    } else if (
                        textFragment.content.trim().includes(' #')
                        // message.content.trim().startsWith('"')
                        // || message.content.trim().startsWith('[')
                        // || /^\d+(\.\d+)?$/.test(message.content.trim())
                    ) {
                        b += `  content: '${textFragment.content.trim()}'\n`;
                    // } else if (message.content.trim().length == 0) {
                    //     b += `  content: ''\n`;
                    } else {
                        b += `  content: ${textFragment.content.trim()}\n`;
                    }
                }
                b += '  metadata:\n';
            }
            b += `    create-time: ${dayjs(message.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')}\n`;
            const filesFragment = message.fragments.find(f => f.type == 'FILE');
            if (filesFragment) {
                b += `    files:\n`;
                for (const file of filesFragment.files) {
                    b += `    - file-id: ${file.file_id}\n`;
                    b += `      file-name: ${file.file_name}\n`;
                    b += `      file-size: ${file.file_size}\n`;
                }
            }
            const resultsFragments = message.fragments.filter(f => f.type == 'SEARCH');
            if (resultsFragments.length) {
                b += `    search-results:\n`;
                for (const search_result of resultsFragments
                    .reduce<{ url: string, title: string }[]>((acc, f) => { acc.push(...f.results); return acc; }, []))
                {
                    // console.log(search_result);
                    b += `    - url: ${search_result.url}\n`;
                    if (search_result.title.trim().startsWith('[')
                        || search_result.title.trim().includes(': ')
                        || search_result.title.trim().includes(' #')
                        || search_result.title.trim().startsWith('#')
                        || search_result.title.trim().startsWith('@')
                        || search_result.title.trim().startsWith('*')
                        || search_result.title.trim().startsWith("'")
                        || search_result.title.trim().endsWith(':')
                        || search_result.title.trim().startsWith('"')
                    ) {
                        if (search_result.title.trim().includes("'")) {
                            b += `      title: "${search_result.title.trim()}"\n`;
                        } else {
                            b += `      title: '${search_result.title.trim()}'\n`;
                        }
                    } else if (!search_result.title.trim()) {
                        b += `      title: (empty)\n`;
                    } else {
                        b += `      title: ${search_result.title.trim()}\n`;
                    }
                }
            }
        }

        await fs.writeFile(`${filename}.yml`, b);
        sessionIndex += 1;

        // console.log(filename);
        const document = yaml.parse(b);
        // const document = yaml.parse(await fs.readFile(`${filename}.yml`, 'utf-8'));

        if (document.name != (session.title?.trim() || '(no title)')) {
            console.log(`session ${filename} unexpected name`);
        }
        if (document.metadata['source'] != 'deepseek-chatapp-migration-202611') {
            console.log(`session ${filename} unexpected source`);
        }
        if (document.metadata['source-id'] != session.id) {
            console.log(`session ${filename} unexpected source id`);
        }
        if (document.metadata['source-create-time'] != dayjs(session.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')) {
            console.log(`session ${filename} unexpected source create time`);
        }
        if (session.inserted_at != session.updated_at
            && document.metadata['source-update-time'] != dayjs(session.updated_at).format('YYYY-MM-DDTHH:mm:ss[Z]')
        ) {
            console.log(`session ${filename} unexpected source update time`);
        }
        for (const [messageId, messageAndId] of Object.entries(session.mapping)) {
            if (messageId == 'root') { continue; }
            const message = messageAndId.message;
            const role = message.fragments.some(f => f.type == 'REQUEST' || f.type == 'FILE') ? 'user' : 'assistant';

            const key = `${role} ${messageId}${messageAndId.parent && messageAndId.parent != 'root' ? `>${messageAndId.parent}` : ''}`;
            const element = document[key];
            if (!element) {
                console.log(`document ${filename} message ${messageId} missing`);
            }
            if (role == 'assistant') {
                let blockIndex = 0;
                const thinkingFragment = message.fragments.find(f => f.type == 'THINK');
                if (thinkingFragment) {
                    if (element.content[blockIndex].kind != 'think') {
                        console.log(`document ${filename} message ${messageId} content[${blockIndex}].kind not think`);
                    }
                    if (element.content[blockIndex].value != thinkingFragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n')) {
                        console.log(`document ${filename} message ${messageId} content[${blockIndex}].value not same`);
                    } else {
                        reverseValidationContentBlockContent += 1;
                    }
                    blockIndex += 1;
                }
                const textFragment = message.fragments.find(f => f.type == 'RESPONSE');
                if (textFragment) {
                    if (element.content[blockIndex].kind != 'text') {
                        console.log(`document ${filename} message ${messageId} content[${blockIndex}].kind not text`);
                    }
                    if (element.content[blockIndex].value != textFragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n')) {
                        console.log(`document ${filename} message ${messageId} content[${blockIndex}].value not same`);
                    } else {
                        reverseValidationContentBlockContent += 1;
                    }
                }
            } else {
                const textFragment = message.fragments.find(f => f.type == 'REQUEST');
                if (element.content != textFragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n')) {
                    console.log(`document ${filename} message ${messageId} content not same`);
                } else {
                    reverseValidationContentBlockContent += 1;
                }
            }
            const metadata = role == 'assistant' ? element.response : element.metadata;
            if (metadata['create-time'] != dayjs(message.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]')) {
                console.log(`document ${filename} message ${messageId} create time not same`);
            }
            const filesFragment = message.fragments.find(f => f.type == 'FILE');
            if (filesFragment) {
                for (const [file, fileIndex] of filesFragment.files.map((f, i) => [f, i] as const)) {
                    const element = metadata.files[fileIndex];
                    if (file.file_id != element['file-id']) {
                        console.log(`document ${filename} message ${messageId} file ${fileIndex} file id not same`);
                    }
                    if (file.file_name != element['file-name']) {
                        console.log(`document ${filename} message ${messageId} file ${fileIndex} file name not same`);
                    }
                    if (file.file_size != element['file-size']) {
                        console.log(`document ${filename} message ${messageId} file ${fileIndex} file size not same`);
                    }
                }
            }
            const resultsFragments = message.fragments.filter(f => f.type == 'SEARCH');
            if (resultsFragments.length) {
                for (const [result, resultIndex] of resultsFragments
                    .reduce<{ url: string, title: string }[]>((acc, f) => { acc.push(...f.results); return acc; }, [])
                    .map((r, i) => [r, i] as const))
                {
                    const element = metadata['search-results'][resultIndex];
                    if (result.url != element.url) {
                        console.log(`document ${filename} message ${messageId} result ${resultIndex} url not same`);
                    }
                    if ((result.title.trim() || '(empty)') != element.title) {
                        console.log(`document ${filename} message ${messageId} result ${resultIndex} title not same`);
                    }
                }
            }
            reverseValidationMessageCount += 1;
        }
        reverseValidationSessionCount += 1;
    }
    console.log(reverseValidationSessionCount, reverseValidationMessageCount, reverseValidationContentBlockContent);
}
const session7s = await read7();

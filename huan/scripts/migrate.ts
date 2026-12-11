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
    | { kind: 'think', value: string, signature: string }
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
interface TrueSession {
    filename: string, // manually include a filename for easy id and navigation
    name: string,
    messages: TrueMessage[],
    metadata: Record<string, any>,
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
        return { filename: filename.split('.')[0], name: session.name, messages, metadata: session.metadata };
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
            width: any, // TODO
            height: any, // TODO
        }[],
    }
    | {
        type: 'TOOL_SEARCH',
        results: {
            url: string,
            title: string,
        }[],
    }
    // no data
    | { type: 'READ_LINK', results: [] }
    | { type: 'CONTENT_RISK', content: string, style: 'WARNING' }

// source 7, deepseek chatapp data migration 202612, from formal export function
// the data structure completely change between 202611 and 202612? the new data structure looks very like source4?
// stage#1: validate session level and message level properties, fix inconsistencies by editing existing data files
// stage#2: remove manifest, session_index, and edit histories

async function read5(): Promise<Session7[]> {
    const baseDirectory = '/data';

    let matchCount = 0;
    let sessionCount = 0;
    let messageCount = 0;
    // let newSessionCount = 0;
    await Promise.all((await fs.readdir(path.join(baseDirectory, 'chat_sessions'))).map(async filename => {
        // lazy to regex match guid, use length and file ext should be enough
        if (filename.length != 41 || !filename.endsWith('.json')) { return; }
        const originalContent = await fs.readFile(path.join(baseDirectory, 'chat_sessions', filename), 'utf-8');
        const session = JSON.parse(originalContent) as Session7;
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

        interface NewFileMetadata {
            id: string,
            name: string,
            size: number,
            media_type: string,
            token_usage: number,
            create_time: string,
            // ids in export data and existing data are all remote id
            // but they are remote id belong to chat app user account, not api user account
            // record them here and cut a short part to use as local id
            provider_id?: string,
            provider_update_time?: string,
            provider_migrate_time?: string,
            image_dimension?: [number, number],
        }
        // files metadata to be stored in session.files
        const allNewFiles: NewFileMetadata[] = [];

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
                        const trueContent = typeof truemessage.content == 'string' ? truemessage.content : (truemessage.content[0] as any).value;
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
                    if (false && truemessage) {
                        // source 202507 have tip-content-risk-category: general | legal, source 202611 don't have
                        // console.log(truemessage.metadata['tip-content-risk-category'], truesession.metadata.source);
                        // RESULT: match
                        if (truesession.metadata.source.endsWith('-202507') && !truemessage.metadata['tip-content-risk-category']) {
                            console.log(`${fheader} tip-content-risk-category mismatch`);
                        } else { matchCount += 1; }

                        // change both of them to this conrete text
                        const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
                        const document = yaml.parseDocument(originalContent);

                        const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}`;
                        const metadataKey = message.role == 'USER' ? 'metadata' : 'response';
                        document.deleteIn([messageKey, metadataKey, 'tip-content-risk-category']);
                        // why do you lose type after if (false)?
                        document.setIn([messageKey, metadataKey, 'content-risk'], (fragment as any).content);
                        const updatedContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
                        const changes = diffLines(originalContent, updatedContent).filter(c => c.added || c.removed);
                        // console.log(changes);
                        if (truesession.metadata.source.endsWith('-202507')) {
                            if (changes.length != 2) {
                                console.log(`${fheader} message metadata fix (4) changes length not 2`);
                            }
                            if (changes[0].added || !changes[0].removed) {
                                console.log(`${fheader} message metadata fix (4) changes[0] not remove`);
                            }
                            if (!changes[1].added || changes[1].removed) {
                                console.log(`${fheader} message metadata fix (4) changes[1] not add`);
                            }
                            // console.log(changes[0].value);
                            if (changes[0].value != `    tip-content-risk-category: general\n` && changes[0].value != `    tip-content-risk-category: legal\n`) {
                                console.log(`${fheader} message metadata fix (4) changes[0] unexpected?`, changes);
                            }
                            if (changes[1].value != `    content-risk: ${(fragment as any).content}\n`) {
                                console.log(`${fheader} message metadata fix (4) changes[1] unexpected?`, changes);
                            }
                        } else {
                            if (changes.length != 1) {
                                console.log(`${fheader} message metadata fix (4) changes length not 1`);
                            }
                            if (!changes[0].added || changes[0].removed) {
                                console.log(`${fheader} message metadata fix (4) changes not add`);
                            }
                            if (changes[0].value != `    content-risk: ${(fragment as any).content}\n`) {
                                console.log(`${fheader} message metadata fix (4) changes unexpected?`, changes);
                            }
                        }
                        // console.log(`write /data/huan-data-stage/${truesession.filename}.yml`);
                        // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, updatedContent);
                        // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, updatedContent);
                    }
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

                        // although non image files not exported, but file information is all recorded
                        if (truemessage) {
                            // RESULT: ok
                            if (!truemessage.metadata.files) {
                                console.log(`${fheader}/file#${fileIndex}: files mismatch`);
                            } else { matchCount += 1; }

                            // source 4 files: id, status, file-name, file-size, token-usage, create-time, update-time
                            // source 4 file id is `file-{guid}`, status is all SUCCESS, update-time is upload time I guess
                            // source 5 files: file-id, file-name, file-size
                            const truefile = truemessage.metadata.files.find((f: any) => (f['file-id'] || f.id.substring(5)) == file.id);
                            // RESULT: all found
                            if (!truefile) {
                                console.log(`${fheader}/file#${fileIndex}: true file not found`);
                            }
                            // console.log(file, truefile);

                            // will be duplicate between messages
                            // const allFileIds = session.messages.map(m => m.fragments.filter(f => f.type == 'FILE').map((f: any) => f.files.map((f: any) => f.id)).flat()).flat();
                            // const allTrueFileIds = truesession.messages.map(m => (m.metadata.files ?? []).map((f: any) => f['file-id'] || f.id.substring(5))).flat();
                            // console.log(allFileIds, allTrueFileIds);

                            // RESULT: ok
                            if (file.file_name != truefile['file-name']) {
                                console.log(`${fheader}/file#${fileIndex}: file name mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (file.file_size != truefile['file-size']) {
                                console.log(`${fheader}/file#${fileIndex}: file size mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: ok
                            if (truefile['token-usage'] && file.token_usage != truefile['token-usage']) {
                                console.log(`${fheader}/file#${fileIndex}: token usage mismatch`);
                            } else { matchCount += 1; }
                            // RESULT: all source 4 time mismatch a lot
                            // original data is same day as session create time at about 202503,
                            // new data is 202512, I think that's the time they are migrated to formal files api, record them both for fun
                            if (truefile['create-time'] && file.inserted_at != truefile['create-time']) {
                                // console.log(`${fheader}/file#${fileIndex}: create time mismatch`, file.inserted_at, truefile['create-time']);
                            }

                            const media_type = file.file_name.endsWith('.jpg') ? 'image/jpeg' : file.file_name.endsWith('.png') ? 'image/png' : 'text/plain';
                            if (file.is_image && media_type == 'text/plain') {
                                console.log(`${fheader}/file#${fileIndex}: unknown image media type`, file.file_name);
                            }

                            const newfile: NewFileMetadata = {
                                id: file.id.substring(0, 4),
                                name: file.file_name,
                                size: file.file_size,
                                media_type,
                                token_usage: file.token_usage,
                                // use source 4 create time first
                                create_time: truefile['create-time'] || file.inserted_at,
                                provider_id: file.id,
                                provider_update_time: truefile['update-time'],
                                provider_migrate_time: truefile['create-time'] && file.inserted_at != truefile['create-time'] ? file.inserted_at : null,
                                image_dimension: file.width && file.height ? [file.width, file.height] : null,
                            };
                            // don't think same id file will have different metadata
                            if (allNewFiles.some(f => f.id == newfile.id)) {
                                const existingFile = allNewFiles.find(f => f.id == newfile.id);
                                // RESULT: none, actually match count 2
                                if (JSON.stringify(existingFile) != JSON.stringify(newfile)) {
                                    console.log(`${fheader}/file#${fileIndex}: new file: duplicate id but not same content?`, existingFile, newfile);
                                } else { matchCount += 1; }
                            } else {
                                allNewFiles.push(newfile);
                            }
                        } else { // don't forget new session also need this

                            const media_type = file.file_name.endsWith('.jpg') ? 'image/jpeg' : file.file_name.endsWith('.png') ? 'image/png'
                                : file.file_name.endsWith('.webp') ? 'image/webp' : 'text/plain';
                            if (file.is_image && media_type == 'text/plain') {
                                console.log(`${fheader}/file#${fileIndex}: unknown image media type`, file.file_name);
                            }
                            const newfile: NewFileMetadata = {
                                id: file.id.substring(0, 4),
                                name: file.file_name,
                                size: file.file_size,
                                media_type,
                                token_usage: file.token_usage,
                                create_time: file.inserted_at,
                                provider_id: file.id,
                                image_dimension: file.width && file.height ? [file.width, file.height] : null,
                            };
                            if (allNewFiles.some(f => f.id == newfile.id)) {
                                const existingFile = allNewFiles.find(f => f.id == newfile.id);
                                // RESULT: none, actually match count 2
                                if (JSON.stringify(existingFile) != JSON.stringify(newfile)) {
                                    console.log(`${fheader}/file#${fileIndex}: new file: duplicate id but not same content?`, existingFile, newfile);
                                } else { matchCount += 1; }
                            } else {
                                allNewFiles.push(newfile);
                            }
                        }
                    }
                }

                // TODO queries: string[], results: { url: string, title: string, snippet: string,
                //   published_at: string iso8601, site_icon: string, site_name: string }[]
                // this is the first time you see query keyword!
                // if (fragment.type == 'TOOL_SEARCH') { console.log(fheader, fragment); }
            }

            // TODO as these files will be edited, I suggest migrate search-results to tool-result, files to files
            // no, server side search tool's results in part of assistant message, currently no content.kind for that
            // TODO convert server side search to generic tool call steps, also for later formal support of server side searches, this make the data more generic
        }
    
        if (allNewFiles.length && truesession) {
            // console.log(header, allNewFiles);

            // change both of them to this conrete text
            const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
            const document = yaml.parseDocument(originalContent);

            // if you are recovering from this (really?), use -backup1.tar.xz
            for (const message of truesession.messages) {
                if (message.metadata.files) {
                    // not figure out how to change plain content to content blocks,
                    // as the following session.files need manual adjust and inspection, change this to manual, too

                    // const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parentId ? `>${message.parentId}` : ''}`;
                    // const metadataKey = message.role == 'user' ? 'metadata' : 'response';
                    // document.deleteIn([messageKey, metadataKey, 'files']);
                }
            }
            
            const fileElements = new yaml.YAMLSeq<yaml.YAMLMap>();
            for (const file of allNewFiles) {
                const fileElement = new yaml.YAMLMap();
                fileElement.add(new yaml.Pair('id', file.id));
                fileElement.add(new yaml.Pair('name', file.name));
                fileElement.add(new yaml.Pair("media-type", file.media_type));
                const metadataElement = new yaml.YAMLMap();
                metadataElement.add(new yaml.Pair("size", file.size));
                metadataElement.add(new yaml.Pair("token-usage", file.token_usage));
                metadataElement.add(new yaml.Pair('create-time', file.create_time));
                metadataElement.add(new yaml.Pair('source-id', file.provider_id));
                if (file.provider_update_time) {
                    metadataElement.add(new yaml.Pair('source-update-time', file.provider_update_time));
                }
                if (file.provider_migrate_time) {
                    metadataElement.add(new yaml.Pair('source-migrate-time', file.provider_migrate_time));
                }
                if (file.image_dimension) {
                    // I think you need token level control to make this inline
                    metadataElement.add(new yaml.Pair('dimension', file.image_dimension));
                }
                fileElement.add(new yaml.Pair("metadata", metadataElement));
                fileElements.add(fileElement);
            }
            document.add(new yaml.Pair('files', fileElements));

            const updatedContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
            // cannot diff on this scale, session with files is not much, can manually compare them in vscode
            console.log(`write /data/huan-data-stage/${truesession.filename}.yml`);
            // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, updatedContent);
            // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, updatedContent);
        }
    }));
    console.log(matchCount, sessionCount, messageCount);

    return;

    for (const [session, sessionIndex] of sessions.map((s, i) => [s, i] as const)) {

        if (!session.mapping) {
            console.log(`session ${session.id}: missing mapping`);
        }
        let hasRoot = false;
        for (const [messageId, messageAndId] of Object.entries(session.mapping)) {

            // this is still using -chat and -reasoner? but not -flash and -pro?
            // source5 has model, but source4 don't have a field to distinguish -chat and -reasoner or -flash and -pro
            // RESULT from later validation: message.model can be regarded as consistent with has-thinking-block
            // but I'd like to add additional model information to distinguish v3, v4 and v4.1, split line according to official news release date
            // source4 data is not changed, source: deepseek-extract implies deepseek v3
            // 2026-04-24 change to -v4-flash and -v4-pro, 2026-09-10 change to -flash and -v4-pro
            if (!['deepseek-chat', 'deepseek-reasoner'].includes(message.model)) {
                console.log(`session ${session.id} message ${messageId} model ${message.model}`);
            }

            // const createTime = dayjs(message.inserted_at).format('YYYY-MM-DDTHH:mm:ss[Z]');
            // console.log(`session ${session.id} message ${messageId} create time ${createTime}`);
            if (!Array.isArray(message.fragments)) {
                console.log(`session ${session.id} message ${messageId} fragments is not array`);
            }
            for (const [fragment, fragmentIndex] of message.fragments.map((f, i) => [f, i] as const)) {
                blockCount += 1;
                if (!['REQUEST', 'RESPONSE', 'THINK', 'SEARCH', 'FILE'].includes(fragment.type)) {
                    console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} unknown type ${fragment.type}`);
                }

                const actualPropertyNames = Object.keys(fragment).filter(p => p != 'type').sort((a, b) => a.localeCompare(b));
                if (fragment.type == 'REQUEST' || fragment.type == 'RESPONSE' || fragment.type == 'THINK') {
                    if (actualPropertyNames.length != 1 || actualPropertyNames[0] != 'content') {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} property name mismatch ${actualPropertyNames}`);
                    }
                    if (typeof fragment.content != 'string') {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} content not string`);
                    }
                } else if (fragment.type == 'FILE') {
                    if (actualPropertyNames.length != 1 || actualPropertyNames[0] != 'files') {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} property name mismatch ${actualPropertyNames}`);
                    }
                    if (!Array.isArray(fragment.files)) {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} files not array`);
                    }
                    for (const [file, fileIndex] of fragment.files.map((f, i) => [f, i] as const)) {
                        // console.log(file);
                        const actualPropertyNames = Object.keys(file).sort((a, b) => a.localeCompare(b));
                        const expectedPropertyNames = ['file_id', 'file_name', 'file_size'].sort((a, b) => a.localeCompare(b));
                        if (actualPropertyNames.length != expectedPropertyNames.length || actualPropertyNames.some((n, i) => expectedPropertyNames[i] != n)) {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} file ${fileIndex} property name mismatch ${actualPropertyNames}`);
                        }
                        if (typeof file.file_id != 'string') {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} file ${fileIndex} file_id not string`);
                        }
                        if (typeof file.file_name != 'string') {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} file ${fileIndex} file_name not string`);
                        }
                        if (typeof file.file_size != 'number') {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} file ${fileIndex} file_size not number`);
                        }
                    }
                } else if (fragment.type == 'SEARCH') {
                    if (actualPropertyNames.length != 1 || actualPropertyNames[0] != 'results') {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} property name mismatch ${actualPropertyNames}`);
                    }
                    if (!Array.isArray(fragment.results)) {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} results not array`);
                    }
                    for (const [result, resultIndex] of fragment.results.map((r, i) => [r, i] as const)) {
                        // console.log(result);
                        // snippet, site name, site icon etc. is not in export data while available in web app
                        // it's not very not ok because I only record these for fun
                        const actualPropertyNames = Object.keys(result).sort((a, b) => a.localeCompare(b));
                        const expectedPropertyNames = ['url', 'title'].sort((a, b) => a.localeCompare(b));
                        if (actualPropertyNames.length != expectedPropertyNames.length || actualPropertyNames.some((n, i) => expectedPropertyNames[i] != n)) {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} result ${resultIndex} property name mismatch ${actualPropertyNames}`);
                        }
                        if (typeof result.url != 'string') {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} result ${resultIndex} url not string`);
                        }
                        if (typeof result.title != 'string') {
                            console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} result ${resultIndex} title not string`);
                        }
                    }
                }

                if (fragment.type == 'REQUEST') {
                    if (truemessage && truemessage.role != 'user') {
                        console.log(`session ${session.id} message ${messageId} fragement ${fragmentIndex} unknown type ${fragment.type}`);
                    }
                }
            }
            // at max 1 for each fragment types, request don't stay with other types I guess
            const requestCount = message.fragments.filter(f => f.type == 'REQUEST').length;
            if (requestCount > 1) {
                console.log(`session ${session.id} message ${messageId} REQUEST fragment more than 1`);
            }
            const responseCount = message.fragments.filter(f => f.type == 'RESPONSE').length;
            const thinkCount = message.fragments.filter(f => f.type == 'THINK').length;
            const filesCount = message.fragments.filter(f => f.type == 'FILE').length;
            const resultsCount = message.fragments.filter(f => f.type == 'SEARCH').length;
            // RESULT: 1 session multiple search fragments, should be multiple server side search tool calls with different queries
            //         but keyword is not exported so collect them together
            if (responseCount > 1 || thinkCount > 1 || filesCount > 1 || resultsCount > 1) {
                console.log(`session ${session.id} message ${messageId} assistant fragment more than 1`);
            }
            if ((requestCount || filesCount) && (responseCount || thinkCount || resultsCount)) {
                console.log(`session ${session.id} message ${messageId} user fragment and assistant fragment appear in same message, ${JSON.stringify({ requestCount, responseCount, thinkCount, filesCount, resultsCount })}`);
            }
            // RESULT: 3 messages, is cancelled assistant message
            if (!(requestCount || filesCount) && !(responseCount || thinkCount || resultsCount)) {
                // console.log(`session ${session.id} message ${messageId} neither user nor assistant?, ${JSON.stringify({ requestCount, responseCount, thinkCount, filesCount, resultsCount })}`);
            }
            // no fragment message don't have children
            if (message.fragments.length == 0 && messageAndId.children.length) {
                console.log(`session ${session.id} message ${messageId} is empty but has children`);
            }

            // same as source 4, deepseek export don't have system message
            const role = requestCount || filesCount ? 'user' : 'assistant';
            if (truemessage && role != truemessage.role) {
                console.log(`session ${session.id} message ${messageId} role not same`);
            }

            // imported data don't have multiple text block or thinking block
            const textFragment = message.fragments.find(f => f.type == 'REQUEST' || f.type == 'RESPONSE');
            const textBlock = truemessage ? truemessage.content.find(c => c.kind == 'text') : null;
            if (textFragment && truemessage) { // not include textblock nullablity in condition implies a text block must be in truemessage validation
                const s5value = textFragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                const s4value = textBlock.value;
                // RESULT: fixed 1 error in source4 result building in 4 messages
                if (s5value != s4value) {
                    // diffCount += 1;
                    console.log(`session ${truesession.filename} message ${messageId} text block not same`);
                    if (diffCount == 1) {
                        console.log(s4value, s5value);
                    }
                }
            }

            const thinkFragment = message.fragments.find(f => f.type == 'THINK');
            const thinkBlock = truemessage ? truemessage.content.find(c => c.kind == 'think') : null;
            if (thinkFragment && truemessage) { // not include thinkblock nullablity in condition implies a think block must be in truemessage validation
                const s5value = thinkFragment.content.trim().split('\n').map(v => v.trimEnd()).join('\n');
                const s4value = thinkBlock.value;
                if (s5value != s4value) {
                    diffCount += 1;
                    console.log(`session ${truesession.filename} message ${messageId} think block not same`);
                    if (diffCount == 1) {
                        console.log(s4value, s5value);
                    }
                }
            }

            if (role == 'user' && message.model == 'deepseek-reasoner') {
                // RESULT: many
                // console.log(`session ${session.title} message ${messageId} is user while model is reasoner`);
            } else if (role == 'assistant') {
                if (thinkFragment && message.model != 'deepseek-reasoner') {
                    console.log(`session ${session.id} message ${messageId} is assistant, has thinking block but not reasoner`);
                // RESULT: some, at least 1 empty message, at least 5 服务器繁忙请稍后再试
                } else if (!thinkFragment && message.model == 'deepseek-reasoner') {
                    // console.log(`session ${session.id} message ${messageId} is assistant, has no thinking block but is reasoner`);
                }
            }

            const files = message.fragments.find(f => f.type == 'FILE')?.files;
            if (files && truemessage) {
                if (!Array.isArray(truemessage.metadata.files)) {
                    console.log(`session ${truesession.filename} message ${messageId} files mismatch`);
                }
                if (files.length != truemessage.metadata.files.length) {
                    console.log(`session ${truesession.filename} message ${messageId} file count mismatch`);
                }
                const s4files = truemessage.metadata.files.sort((f1: Message4File, f2: Message4File) => f1.id.localeCompare(f2.id));
                const s5files = [...files].sort((f1, f2) => f1.file_id.localeCompare(f2.file_id));
                for (let fileIndex = 0; fileIndex < s4files.length; fileIndex += 1) {
                    const s4file = s4files[fileIndex];
                    const s5file = s5files[fileIndex];
                    if (s4file.id != `file-${s5file.file_id}`) {
                        console.log(`session ${truesession.filename} message ${messageId} file ${fileIndex} id not same`);
                    }
                    if (s4file['file-name'] != s5file.file_name) {
                        console.log(`session ${truesession.filename} message ${messageId} file ${fileIndex} name not same`);
                    }
                    if (s4file['file-size'] != s5file.file_size) {
                        console.log(`session ${truesession.filename} message ${messageId} file ${fileIndex} size not same`);
                    }
                }
            }

            const results = message.fragments.filter(f => f.type == 'SEARCH')
                .reduce<{ url: string, title: string }[]>((acc, f) => { acc.push(...f.results); return acc; }, []);
            if (results.length && truemessage) {
                if (!Array.isArray(truemessage.response?.['search-results'])) {
                    console.log(`session ${truesession.filename} message ${messageId} search-results mismatch`);
                } else {
                    if (results.length != truemessage.response['search-results'].length) {
                        console.log(`session ${truesession.filename} message ${messageId} search result count mismatch`);
                    }
                    const s4results = truemessage.response['search-results'].sort((f1: Message4Result, f2: Message4Result) => f1.url.localeCompare(f2.url));
                    const s5results = [...results].sort((f1, f2) => f1.url.localeCompare(f2.url));
                    for (let resultIndex = 0; resultIndex < s4results.length; resultIndex += 1) {
                        const s4file = s4results[resultIndex];
                        const s5file = s5results[resultIndex];
                        if (s4file.url != s5file.url) {
                            console.log(`session ${truesession.filename} message ${messageId} result ${resultIndex} url not same`);
                        }
                        if (s4file.title != s5file.title.trim()) {
                            // RESULT: ' #' again
                            console.log(`session ${truesession.filename} message ${messageId} result ${resultIndex} title not same, ${s4file.title}, ${s5file.title.trim()}`);
                        }
                    }
                    // console.log(s4results, s5results);
                }
            }
        }
        if (!hasRoot) {
            console.log(`session ${session.id} no root`);
        }
    }
    console.log(sessionCount, existingSessionCount, messageCount, blockCount);
    return sessions;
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
const session5s = await read5();
// await write5(session5s);

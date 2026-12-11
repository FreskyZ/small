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

// although session3, session4, session6, sessionalt1-3 are all gone, keep the name to make it unique
interface SessionIndex5 {
    id: string,
    title: string,
    pinned: boolean,
    message_count: number,
    inserted_at: string, // iso8601
    updated_at: string, // iso8601
}
interface Session5 {
    id: string,
    title: string,
    pinned: boolean,
    current_message_id: number,
    inserted_at: string, // iso8601
    updated_at: string, // iso8601
    messages: Message5[],
}
// this is very source4
interface Message5 {
    id: number,
    parent_id?: number,
    role: 'USER' | 'ASSISTANT',
    status: 'FINISHED' | 'CONTENT_FILTER' | 'INCOMPLETE' | 'TIMEOUT',
    thinking_enabled: boolean,
    search_enabled: boolean,
    accumulated_token_usage: number,
    inserted_at: string,
    fragments: Fragment5[],
}
type Fragment5 =
    | { type: 'REQUEST', content: string }
    | { type: 'RESPONSE', content: string }
    | { type: 'TEMPLATE_RESPONSE', content: string }
    | { type: 'THINK', content: string }
    | { type: 'FILE', files: { file_id: string, file_name: string, file_size: string }[] }
    | { type: 'TOOL_SEARCH', results: { url: string, title: string }[] }
    // no data
    | { type: 'READ_LINK', results: [] }
    | { type: 'CONTENT_RISK', content: string, style: string }

// source#5, deepseek chat app data migration, from formal export function
// the data structure completely change between 20261105 and 20261205? the new data structure looks very like source4?

async function read5(): Promise<Session5[]> {
    const baseDirectory = '/data';

    const manifest = JSON.parse(await fs.readFile(path.join(baseDirectory, 'manifest.json'), 'utf-8'));
    if (manifest.export_format_version != 3) {
        console.log(`manifest.export_format_version not 3`);
        return [];
    }
    const sessionIndexes = JSON.parse(await fs.readFile(path.join(baseDirectory, 'chat_session_index.json'), 'utf-8')) as SessionIndex5[];

    let matchCount = 0;
    for (const sessionIndex of sessionIndexes) {
        // RESULT: all have id
        if (typeof sessionIndex.id != 'string' || !sessionIndex.id) {
            console.log(`index: missing id?`);
        } else { matchCount += 1; }
        // RESULT: no unexpected data structure
        const actualProperties = Object.keys(sessionIndex).sort((a, b) => a.localeCompare(b));
        const expectProperties = ['id', 'title', 'pinned', 'message_count', 'inserted_at', 'updated_at'].sort((a, b) => a.localeCompare(b));
        if (actualProperties.length != expectProperties.length || actualProperties.some((n, i) => expectProperties[i] != n)) {
            console.log(`index: ${sessionIndex.id} property name mismatch ${actualProperties}`);
        } else { matchCount += 1; }

        // RESULT: classic 1 content filtered session
        if (typeof sessionIndex.title != 'string' || !sessionIndex.title) {
            // console.log(`index: ${sessionIndex.id} missing title?`);
        } else { matchCount += 1; }
        // RESULT: none
        if (typeof sessionIndex.pinned != 'boolean') {
            console.log(`index: ${sessionIndex.id} pinned not boolean?`);
        } else { matchCount += 1; }
        // RESULT: none, I don't use this web ui feature
        if (sessionIndex.pinned) {
            console.log(`${sessionIndex.id}: pinned`);
        }
        // RESULT: none
        if (!sessionIndex.inserted_at || !dayjs(sessionIndex.inserted_at).isValid()) {
            console.log(`index: ${sessionIndex.id} invalid create time`);
        } else { matchCount += 1; }
        // RESULT: none
        if (!sessionIndex.updated_at || !dayjs(sessionIndex.updated_at).isValid()) {
            console.log(`index: ${sessionIndex.id} invalid update time`);
        } else { matchCount += 1; }
        // RESULT: none
        if (typeof sessionIndex.message_count != 'number') {
            console.log(`index: ${sessionIndex.id} message_count not number?`);
        } else { matchCount += 1; }
        // RESULT: none
        if (!sessionIndex.message_count) {
            console.log(`${sessionIndex.id} no message`);
        }
    }
    console.log(matchCount);

    matchCount = 0;
    let sessionCount = 0;
    let messageCount = 0;
    // let newSessionCount = 0;
    for (const filename of await fs.readdir(path.join(baseDirectory, 'chat_sessions'))) {
        // lazy to regex match guid, use length and file ext should be enough
        if (filename.length != 41 || !filename.endsWith('.json')) { continue; }
        const originalContent = await fs.readFile(path.join(baseDirectory, 'chat_sessions', filename), 'utf-8');
        const session = JSON.parse(originalContent) as Session5;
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

        // if (truesession && !truesession.metadata.source.startsWith('deepseek-chatapp-migration-')) {
        //     console.log(`${header} unexpected source`, truesession.metadata.source);
        // } else { matchCount += 1; }

        // migrate source4 deepseek-extract-2025 to deepseek-chatapp-migration-202507
        // RESULT: good for this mismatch
        if (false && truesession && truesession.metadata.source != 'deepseek-chatapp-migration-202611') {
            // console.log(truesession.metadata.source);
            const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
            const document = yaml.parseDocument(originalContent);
            // if you are restoring, the backup file before this overwrite is -fix6
            document.setIn(['metadata', 'source'], 'deepseek-chatapp-migration-202507');
            // it even detects some unnecessary |-!
            const newContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
            const changes = diffLines(originalContent, newContent).filter(c => c.added || c.removed);
            // console.log(changes);
            if (changes.length != 2) {
                console.log(`${header} message metadata fix (3) changes length not 2`, changes);
            }
            if (changes[0].added || !changes[0].removed) {
                console.log(`${header} message metadata fix (3) changes[0] not remove`);
            }
            if (!changes[1].added || changes[1].removed) {
                console.log(`${header} message metadata fix (3) changes[1] not add`);
            }
            // console.log(changes[0].value);
            if (changes[0].value != `  source: deepseek-extract-2025\n`) {
                console.log(`${header} message metadata fix (3) changes[0] unexpected?`, changes);
            }
            if (changes[1].value != `  source: deepseek-chatapp-migration-202507\n`) {
                console.log(`${header} message metadata fix (3) changes[1] unexpected?`, changes);
            }
            // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, newContent);
            // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, newContent);
        }

        const sessionIndex = sessionIndexes.find(i => i.id == session.id);
        if (!sessionIndex) {
            console.log(`${header}: session index mismatch`);
        } else { matchCount += 1; }

        // RESULT: classic 1 content filtered session
        if (typeof session.title != 'string' || !session.title) {
            console.log(`${header}: missing title`);
        } else { matchCount += 1; }
        // RESULT: ok
        if (session.title && session.title != sessionIndex.title) {
            console.log(`${header}: title mismatch (1)`);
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
        if (session.inserted_at != sessionIndex.inserted_at || session.updated_at != sessionIndex.updated_at) {
            console.log(`${header} time mismatch (1)`);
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

        // only source 4 have this field
        // UPDATE: fixed for original source 5 sessions
        // RESULT: ok
        if (truesession && session.current_message_id
            // && truesession.metadata.source == 'deepseek-extract-2025'
            && session.current_message_id != truesession.metadata['source-current-message-id']
        ) {
            console.log(`${header} current-message-id mismatch`, session.current_message_id, truesession.metadata['source-current-message-id']);
        } else { matchCount += 1; }
        if (false && truesession && truesession.metadata.source != 'deepseek-extract-2025') {
            const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
            const document = yaml.parseDocument(originalContent);
            document.setIn(['metadata', 'source-current-message-id'], session.current_message_id);
            // 我超 nodejs yaml 甚至可以给超长内容换行，你官方libyaml写的什么玩意儿
            const newContent = document.toString({ indentSeq: false, lineWidth: 0 });
            const changes = diffLines(originalContent, newContent).filter(c => c.added || c.removed);
            if (changes.length != 1) {
                console.log(`${header} current-message-id fix changes length not 1`);
            }
            if (!changes[0].added || changes[0].removed) {
                console.log(`${header} current-message-id fix changes not added`);
            }
            if (changes[0].value != `  source-current-message-id: ${session.current_message_id}\n`) {
                console.log(`${header} current-message-id fix changes unexpected?`, changes);
            }
            // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, newContent);
            // for f in /data/huan-data/*.yml; do
            //     name=$(basename "$f")
            //     [ -f "/data/huan-data-stage/$name" ] && diff --changed-group-format='%<%>\n' --unchanged-group-format='' "$f" "/data/huan-data-stage/$name"
            // done
            // after all these validations this looks good enough
            // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, newContent);
        }

        // RESULT: ok
        if (session.messages.length != sessionIndex.message_count) {
            console.log(`${header} session count mismatch (1)`);
        } else { matchCount += 1; }
        // RESULT: ok, no message count change for existing sessions
        if (truesession && session.messages.length != truesession.messages.length) {
            console.log(`${header} session count mismatch (2)`);
        } else { matchCount += 1; }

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

            // RESULT: ok
            if (!['USER', 'ASSISTANT'].includes(message.role)) {
                console.log(`${mheader} unexpected role`);
            } else { matchCount += 1; }
            // RESULT: ok
            if (truemessage && message.role.toLowerCase() != truemessage.role) {
                console.log(`${mheader} role mismatch`);
            } else { matchCount += 1; }

            // original source 5 only have create time
            // RESULT: ok
            if (truemessage && !dayjs(message.inserted_at)
                .isSame(dayjs((truemessage.metadata || truemessage.response)['create-time']), 'second')
            ) {
                console.log(`${mheader} time mismatch`);
            } else { matchCount += 1; }

            // before updating original source 5, validate these properties themselves

            // RESULT: ok
            // incomplete is user cancel, timeout is server is busy I guess
            if (!['FINISHED', 'CONTENT_FILTER', 'INCOMPLETE', 'TIMEOUT'].includes(message.status)) {
                console.log(`${mheader} unexpected status`, message.status);
            } else { matchCount += 1; }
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

            if (truesession) {
                const truemetadata = truemessage.metadata || truemessage.response;
                // RESULT: many timeout sessions are marked FINISHED in source 4, this also need fix
                if (message.status != truemetadata.status) {
                    console.log(`${mheader} status mismatch`, message.status, truemetadata.status);
                } else { matchCount += 1; }
                // RESULT: none
                if (message.thinking_enabled && !truemetadata['thinking-enabled']) {
                    console.log(`${mheader} thinking enabled mismatch`);
                } else { matchCount += 1; }
                // RESULT: none
                if (message.search_enabled && !truemetadata['search-enabled']) {
                    console.log(`${mheader} search enabled mismatch`);
                } else { matchCount += 1; }
                // RESULT: none
                if (message.accumulated_token_usage && message.accumulated_token_usage != truemetadata['accumulated-token-usage']) {
                    console.log(`${mheader} accumulated token usage mismatch`, message.accumulated_token_usage, truemetadata['accumulated-token-usage']);
                } else { matchCount += 1; }
            }
            // RESULT: good for these properties
            if (false && truesession && truesession.metadata.source != 'deepseek-extract-2025') {
                // create-time, files, search-results
                // if (Object.keys(truemessage.metadata || truemessage.response).filter(k => k != 'create-time').length) {
                //     console.log(`${messageHeader} original source 5 have additional metadata?`);
                // }
                const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
                const document = yaml.parseDocument(originalContent);
                if (!message.accumulated_token_usage) { continue; }

                const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}`;
                const metadataKey = message.role == 'USER' ? 'metadata' : 'response';
                // if you are restoring (really?) the backup file before this overwrite is -fix1
                // document.setIn([messageKey, metadataKey, 'status'], message.status);
                // if you are restoring, the backup file before this overwrite is -fix2
                // document.setIn([messageKey, metadataKey, 'thinking-enabled'], true);
                // if you are restoring, the backup file before this overwrite is -fix3
                // document.setIn([messageKey, metadataKey, 'search-enabled'], true);
                // if you are restoring, the backup file before this overwrite is -fix4
                document.setIn([messageKey, metadataKey, 'accumulated-token-usage'], message.accumulated_token_usage);
                const newContent = document.toString({ indentSeq: false, lineWidth: 0 });
                const changes = diffLines(originalContent, newContent).filter(c => c.added || c.removed);
                // console.log(changes);
                if (changes.length != 1) {
                    console.log(`${mheader} message metadata fix changes length not 1`);
                }
                if (!changes[0].added || changes[0].removed) {
                    console.log(`${mheader} message metadata fix changes not added`);
                }
                // console.log(changes[0].value);
                if (changes[0].value != `    accumulated-token-usage: ${message.accumulated_token_usage}\n`) {
                    console.log(`${mheader} message metadata fix changes unexpected?`, changes);
                }
                // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, newContent);
                // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, newContent);
            }
            // RESULT: good for this mismatch
            if (false && truesession && message.status != (truemessage.metadata || truemessage.response).status) {
                // console.log(header, message.status, (truemessage.metadata || truemessage.response).status);
                const originalContent = await fs.readFile(`/data/huan-data/${truesession.filename}.yml`, 'utf-8');
                const document = yaml.parseDocument(originalContent);

                const messageKey = `${message.role.toLowerCase()} ${message.id}${message.parent_id ? `>${message.parent_id}` : ''}`;
                const metadataKey = message.role == 'USER' ? 'metadata' : 'response';
                // if you are restoring, the backup file before this overwrite is -fix5
                document.setIn([messageKey, metadataKey, 'status'], message.status);
                const newContent = document.toString({ indentSeq: false, lineWidth: 0, flowCollectionPadding: false });
                const changes = diffLines(originalContent, newContent).filter(c => c.added || c.removed);
                // console.log(changes);
                if (changes.length != 2) {
                    console.log(`${mheader} message metadata fix (2) changes length not 1`);
                }
                if (changes[0].added || !changes[0].removed) {
                    console.log(`${mheader} message metadata fix (2) changes[0] not remove`);
                }
                if (!changes[1].added || changes[1].removed) {
                    console.log(`${mheader} message metadata fix (2) changes[1] not add`);
                }
                // console.log(changes[0].value);
                if (changes[0].value != `    status: ${(truemessage.metadata || truemessage.response).status}\n`) {
                    console.log(`${mheader} message metadata fix (2) changes[0] unexpected?`, changes);
                }
                if (changes[1].value != `    status: ${message.status}\n`) {
                    console.log(`${mheader} message metadata fix (2) changes[1] unexpected?`, changes);
                }
                // await fs.writeFile(`/data/huan-data-stage/${truesession.filename}.yml`, newContent);
                // await fs.writeFile(`/data/huan-data/${truesession.filename}.yml`, newContent);
            }

            for (const [fragment, fragmentIndex] of message.fragments.map((f, i) => [f, i] as const)) {
                const fheader = `${mheader}/fragment#${fragmentIndex}`;
                if (!['REQUEST', 'RESPONSE', 'TEMPLATE_RESPONSE', 'THINK', 'FILE', 'TOOL_SEARCH', 'READ_LINK', 'CONTENT_RISK'].includes(fragment.type)) {
                    console.log(`${fheader}: unknown fragment type`, fragment.type);
                }

                // TODO nearly all timeout, but some content risk, parameter only content: string
                // if (fragment.type == 'TEMPLATE_RESPONSE') { console.log(fheader, fragment); }
                // TODO files: { id: string, file_name: string, file_size: number, token_usage: number,
                //  inserted_at: string iso8601, export_path: TODO, is_image: TODO bool, width: TODO number?, height: TODO number? }[]
                // TODO also session-id directory's content
                // if (fragment.type == 'FILE') { console.log(fheader, fragment); }
                // TODO queries: string[], results: { url: string, title: string, snippet: string,
                //   published_at: string iso8601, site_icon: string, site_name: string }[]
                // this is the first time you see query keyword!
                // if (fragment.type == 'TOOL_SEARCH') { console.log(fheader, fragment); }
                // TODO no data, what's the sessions
                // if (fragment.type == 'READ_LINK') { console.log(fheader, fragment); }
                // TODO all generic, but one special
                // if (fragment.type == 'CONTENT_RISK') { console.log(fheader, fragment); }

            }

            // TODO as these files will be edited, I suggest migrate search-results to tool-result, files to files
            // no, server side search tool's results in part of assistant message, currently no content.kind for that
            // TODO convert server side search to generic tool call steps, also for later formal support of server side searches, this make the data more generic
            // TODO rename deepseek-extract-2025 to deepseek-chatapp-migration-202507, same structure as deepseek-chatapp-migration-202611
        }
    }
    console.log(matchCount, sessionCount, messageCount);

    return;

    for (const [session, sessionIndex] of sessions.map((s, i) => [s, i] as const)) {

        if (!session.mapping) {
            console.log(`session ${session.id}: missing mapping`);
        }
        let hasRoot = false;
        for (const [messageId, messageAndId] of Object.entries(session.mapping)) {

            messageCount += 1;
            const message = messageAndId.message;
            if (!message) {
                console.log(`session ${session.id} message ${messageId} no body`);
            }
            if ((+messageId).toString() != messageId) {
                console.log(`session ${session.id} message ${messageId} is not integer`);
            }
            const truemessage = truesession ? truesession.messages.find(m => m.id == +messageId) : null;
            if (truesession && !truemessage) {
                console.log(`session ${truesession.filename} message ${messageId} not found in existing data`);
            }
            if (truemessage && messageAndId.parent != 'root' && +messageAndId.parent != truemessage.parentId) {
                console.log(`session ${truesession.filename} message ${messageId} parent id not same`);
            }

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
async function write5(sessions: Session5[]) {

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

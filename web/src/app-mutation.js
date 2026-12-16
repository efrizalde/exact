async function appMutationStart(entry) {
  const {appSource, args} = entry.request;
  let reply;
  try {
    const current = () => !hidden && mutations[entry.mutation].active.includes(entry);
    const module = await $appLoad(appSource,current);
    if (!current()) return;
    const call = module[appSource];
    reply = {value: await call(...args)};
  } catch (error) {
    reply = {kind: 'Error', code: $appCode(error), message: $appMessage(error)};
  }
  complete(entry.capability, reply);
}

function appMutationReply(entry, reply) {
  const source = entry.request.appSource;
  if (reply.kind) return {failure: [reply.code || 'error', source + ': ' + reply.message, '']};
  try {
    return {value: mutations[entry.mutation].decode(reply.value)};
  } catch (error) {
    return {failure: ['shape', source + ': ' + error.message, '']};
  }
}

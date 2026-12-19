// Create once at sign-in. Token refresh keeps the login and its generation.
import {randomBytes} from 'node:crypto';

export function login(subject) {
  return {subject, generation: randomBytes(16).toString('base64url')};
}

// Resolve the HttpOnly cookie once. Pass that same login to the handler so
// a concurrent sign-in cannot retarget work after the comparison.
export async function withLogin(request, current, handle) {
  const generation = current?.generation ?? 'none';
  if (request.headers.get('Exact-Login') !== generation) {
    return new Response(null, {
      status: 409,
      headers: {'Exact-Login': 'changed', 'Cache-Control': 'no-store'},
    });
  }
  const response = await handle(current);
  response.headers.set('Exact-Login', generation);
  return response;
}

export function session(current) {
  return Response.json({
    state: current ? 'signed-in' : 'signed-out', subject: current?.subject ?? '', error: '',
  }, {headers: {'Exact-Login': current?.generation ?? 'none', 'Cache-Control': 'no-store'}});
}

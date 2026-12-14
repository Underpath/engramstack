import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api, type User } from '../api'
import { Sleeves } from '../Sleeves'
import { ErrorNote, useTitle } from '../ui'

export function SignIn({ setup }: { setup: boolean }) {
  useTitle('Sign in')
  const client = useQueryClient()
  const submit = useMutation({
    mutationFn: (form: FormData) =>
      api<User>(setup ? '/setup' : '/login', 'POST', {
        username: form.get('username'),
        password: form.get('password'),
      }),
    onSuccess: () => client.resetQueries(),
  })
  return (
    <main className="signin">
      <Sleeves />
      <div className="signin-box">
        <header>
          <img src="/icon.svg" alt="" />
          <h1>Engramstack</h1>
        </header>
        <p>{setup ? 'Create the admin account to get started.' : 'Sign in to your collection.'}</p>
        <form
          onSubmit={(e) => {
            e.preventDefault()
            submit.mutate(new FormData(e.currentTarget))
          }}
        >
          <label>
            Name
            <input name="username" autoComplete="username" maxLength={40} required autoFocus />
          </label>
          <label>
            Password
            <input
              name="password"
              type="password"
              autoComplete={setup ? 'new-password' : 'current-password'}
              minLength={setup ? 8 : undefined}
              required
            />
            {setup && <small>At least 8 characters.</small>}
          </label>
          <ErrorNote error={submit.error} />
          <button className="primary" disabled={submit.isPending}>
            {setup ? 'Create account' : 'Sign in'}
          </button>
        </form>
      </div>
    </main>
  )
}

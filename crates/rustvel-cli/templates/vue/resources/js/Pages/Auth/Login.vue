<script setup>
import { Link, useForm } from "@inertiajs/vue3";
import Field from "../../Components/Field.vue";
import AppLayout from "../../Layouts/AppLayout.vue";

const form = useForm({ email: "", password: "", remember: false });
const submit = () => form.post("/login", { onFinish: () => form.reset("password") });
</script>

<template>
  <AppLayout title="Sign in">
    <form class="card" @submit.prevent="submit">
      <h1>Sign in</h1>
      <Field label="Email" type="email" v-model="form.email" :error="form.errors.email" required />
      <Field label="Password" type="password" v-model="form.password" :error="form.errors.password" required />
      <label class="check"><input type="checkbox" v-model="form.remember" /> Remember me</label>
      <button :disabled="form.processing">Sign in</button>
      <p class="muted">
        <Link href="/forgot-password">Forgot your password?</Link> · <Link href="/register">Create an account</Link>
      </p>
    </form>
  </AppLayout>
</template>

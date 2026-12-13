<script setup>
import { Link, useForm } from "@inertiajs/vue3";
import Field from "../../Components/Field.vue";
import AppLayout from "../../Layouts/AppLayout.vue";

const form = useForm({ name: "", email: "", password: "", password_confirmation: "" });
const submit = () => form.post("/register", { onFinish: () => form.reset("password", "password_confirmation") });
</script>

<template>
  <AppLayout title="Register">
    <form class="card" @submit.prevent="submit">
      <h1>Create an account</h1>
      <Field label="Name" v-model="form.name" :error="form.errors.name" required />
      <Field label="Email" type="email" v-model="form.email" :error="form.errors.email" required />
      <Field label="Password" type="password" v-model="form.password" :error="form.errors.password" required />
      <Field label="Confirm password" type="password" v-model="form.password_confirmation" required />
      <button :disabled="form.processing">Register</button>
      <p class="muted">Already registered? <Link href="/login">Sign in</Link></p>
    </form>
  </AppLayout>
</template>

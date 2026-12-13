<script setup>
import { useForm } from "@inertiajs/vue3";
import Field from "../../Components/Field.vue";
import AppLayout from "../../Layouts/AppLayout.vue";

const props = defineProps({ token: String, email: String });
const form = useForm({ token: props.token, email: props.email || "", password: "", password_confirmation: "" });
</script>

<template>
  <AppLayout title="Choose a new password">
    <form class="card" @submit.prevent="form.post('/reset-password')">
      <h1>Choose a new password</h1>
      <Field label="Email" type="email" v-model="form.email" :error="form.errors.email" required />
      <Field label="New password" type="password" v-model="form.password" :error="form.errors.password" required />
      <Field label="Confirm password" type="password" v-model="form.password_confirmation" required />
      <button :disabled="form.processing">Reset password</button>
    </form>
  </AppLayout>
</template>

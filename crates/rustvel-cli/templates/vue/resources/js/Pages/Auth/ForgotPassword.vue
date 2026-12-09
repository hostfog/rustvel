<script setup>
import { useForm } from "@inertiajs/vue3";
import Field from "../../Components/Field.vue";
import AppLayout from "../../Layouts/AppLayout.vue";

const form = useForm({ email: "" });
</script>

<template>
  <AppLayout title="Reset your password">
    <form class="card" @submit.prevent="form.post('/forgot-password')">
      <h1>Reset your password</h1>
      <Field label="Email" type="email" v-model="form.email" :error="form.errors.email" required />
      <button :disabled="form.processing">Email me a reset link</button>
    </form>
  </AppLayout>
</template>

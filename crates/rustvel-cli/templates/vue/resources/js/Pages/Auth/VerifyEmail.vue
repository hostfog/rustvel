<script setup>
import { useForm } from "@inertiajs/vue3";
import AppLayout from "../../Layouts/AppLayout.vue";

const form = useForm({});
</script>

<template>
  <AppLayout title="Verify your email">
    <div class="card">
      <h1>Verify your email</h1>
      <p class="muted">We've sent a link to your email address. Click it to finish setting up your account.</p>
      <form @submit.prevent="form.post('/email/verification-notification')">
        <button :disabled="form.processing">Send the link again</button>
      </form>
    </div>
  </AppLayout>
</template>
